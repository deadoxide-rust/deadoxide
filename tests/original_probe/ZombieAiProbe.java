import java.io.PrintStream;
import java.util.Random;
import zombie.characters.IsoPlayer;
import zombie.characters.IsoZombie;
import zombie.characters.SurvivorDesc;
import zombie.core.random.RandAbstract;
import zombie.core.random.RandStandard;
import zombie.core.skinnedmodel.population.OutfitRNG;
import zombie.iso.IsoCamera;
import zombie.iso.IsoCell;
import zombie.iso.IsoChunk;
import zombie.iso.IsoChunkMap;
import zombie.iso.IsoGridSquare;
import zombie.iso.IsoObject;
import zombie.network.GameServer;
import zombie.network.ServerLOS;
import zombie.network.ServerMap;
import zombie.SandboxOptions;

// The ORIGINAL zombie AI run headless: the zombie of a seed on the square (8280, 11670, 0) of the harness's world and a
// player stand-in a fixed offset away, ticked as the single-player game's world ticks its objects (preupdate, update,
// postupdate). `GameServer.server` is false from before the zombie is built until the scenario ends (the zombie's variable
// callbacks, its animation update cadence and the square lookups are the single-player ones then), the world has an
// IsoChunkMap around the player and ServerLOS.init() ran; the dedicated server's world is otherwise as the other probes have
// it. Scenario "zai:<seed>:<ticks>:<dx>:<dy>:<mode>": the player stands at (8280.5 + dx, 11670.5 + dy); `force` sets the
// zombie's target to the player (and timeSinceSeenFlesh to 0) before every tick, `none` leaves the zombie without a target.
// Per tick: the draws of the global Rand, the action context's state, the AI state, position, direction, health, target,
// the path behaviour and the animation variables the states read.
public class ZombieAiProbe {
    static int curTick;

    /** A java.util.Random that prints the Java stack of every draw (PZ_RANDTRACE). */
    static final class TraceRandom extends Random {
        TraceRandom(long seed) { super(seed); }
        private void tr(String k) {
            StringBuilder sb = new StringBuilder("RANDTRACE tick=" + curTick + " " + k);
            for (StackTraceElement e : new Throwable().getStackTrace()) {
                String c = e.getClassName();
                if (c.startsWith("zombie.")) sb.append("\n    ").append(c).append('.').append(e.getMethodName()).append(':').append(e.getLineNumber());
            }
            System.err.println(sb);
        }
        @Override public int nextInt(int bound) { tr("nextInt(" + bound + ")"); return super.nextInt(bound); }
        @Override public float nextFloat() { tr("nextFloat"); return super.nextFloat(); }
    }
    static final String[] VARS = {
        "bLunge", "bMoving", "bPathfind", "bHasTarget", "bCanSeeTarget", "bAttack", "isFacingTarget", "alerted", "bThump",
        "bKnockedDown", "bOnFloor", "bStaggerBack", "hashitreaction", "AttackType", "AttackOutcome", "AttackDidDamage", "ZombieBiteDone",
        "angle", "animAngle", "twist", "targetTwist", "shoulderTwist", "excessTwist", "angleStepDelta", "angleTwistDelta", "isTurning",
        "isTurning90", "isTurningAround", "previousState", "bStopLunging", "lungeTimer", "distanceToTarget", "stateEventDelayTimer"
    };

    static final java.util.Set<String> NO_READ = new java.util.HashSet<>(java.util.Arrays.asList("useragdollvehiclecollision", "isonback", "isupright", "canragdoll", "anygrappleanim", "numtwistbones", "grappleanim"));

    // the variables whose getters make the animation player: read once it exists (the first animation frame makes it), "?" before
    static final String[] RAG = {
        "canRagdoll", "isUpright", "isOnBack", "anyGrappleAnim", "grappleAnim", "numTwistBones", "useRagdollVehicleCollision"
    };

    static String vars(IsoZombie z) {
        StringBuilder sb = new StringBuilder();
        for (String n : VARS) {
            var s = z.getVariable(n);
            sb.append(n).append('=').append(s == null ? "-" : s.getValueString()).append(' ');
        }
        boolean made = z.hasAnimationPlayer();
        for (String n : RAG) {
            sb.append(n).append('=').append(made ? z.getVariable(n).getValueString() : "?").append(' ');
        }
        return sb.toString().trim();
    }

    static void scenario(PrintStream out, String spec, IsoCell cell) throws Exception {
        String[] p = spec.split(":");
        // fields after the mode (optional): `at=<x>,<y>` the zombie's start position; `thump=<N>,<x>,<y>` at tick N the
        // zombie's thump target is set to the door or window of the square (x, y, 0), as a collision with it would set it;
        // `strength=<n>` the lore option ZombieLore.Strength; `crowd=<n>,<x>,<y>` n zombies that only stand at (x, y) in the
        // cell's zombie list (the thumpers `getSurroundingThumpers` counts), never updated; `walk=<N>,<x>,<y>` before tick
        // N the zombie goes to a sound on square (x, y) in a straight walk (the path finder's turn is forced off);
        // `barricade=<planks>,<opposite>[,<health>]` the thumped object gets a barricade of planks on its own square (0)
        // or on the opposite one (1), each plank's health set to <health> if given; `chunks=<wx>,<wy>` the 2x2 block of
        // chunks the scenario stands on (default 1034,1458); `move=<N>,<x>,<y>[,<N>,<x>,<y>...]` before tick N the player
        // stand-in stands at (x, y); `open=1` the thump= window is open before the first tick;
        // `bump=<N>,<type>` before tick N the zombie's bump type is set, as a collision sets it; `see=1` what the player's
        // line of sight does and a headless run never computes: the player could see every square of the chunk block, and
        // before every tick the zombie has seen its target for a second (it also sets a fixed weather, prints the player
        // and its body, and swaps the player's sound emitter for the game's dummy one); `hurt=<h>` (with see=1) every
        // body part of the player has that health; `corpse=<x>,<y>[,<n>]` the corpse of another player lies there, in whose
        // list of eating zombies n zombies already are, and the zombie's wait before it searches for corpses is over.
        // `force` stops once the player is dead; `ragdoll=1` the zombie is drawn (its bones move) and the physics library
        // holds the chunk block: 3 steps before every tick, and a RAG line after it; `shot=<N>,<part>,<gun>[,<health>]`
        // before tick N what a bullet does to the zombie besides the damage: the reaction and the body part's impulse
        float zx = 8280.5f, zy = 11670.5f;
        int thumpTick = -1, thumpX = 0, thumpY = 0;
        int thumpObjTick = -1, thumpObjX = 0, thumpObjY = 0;
        int strength = -1, crowd = 0, speed = -1, cognition = -1, attackers = 0;
        int fenceThumpers = -1;
        float fenceDmgMult = -1;
        float crowdX = 0, crowdY = 0, attackersX = 0, attackersY = 0;
        java.util.List<int[]> sqZombieSpecs = new java.util.ArrayList<>();
        int walkTick = -1, walkX = 0, walkY = 0;
        int planks = 0, opposite = 0, plankHealth = -1;
        int metalKind = 0, metalOpp = 0, metalHealth = -1;
        int blockX = 1034, blockY = 1458;
        java.util.Map<Integer, float[]> moves = new java.util.HashMap<>();
        boolean open = false;
        int lockOverride = -1;
        int objDmg = -1;
        boolean glass = false;
        boolean see = false;
        float hurt = -1, corpseX = -1, corpseY = -1;
        int eaters = 0;
        boolean ragdoll = false;
        String[] shot = null;
        // `boom=<tick>,<part>,<device>,<dx>,<dy>[,<power>]`: before that tick the explosion of a device on the square
        // (dx, dy) from the zombie's
        String[] boom = null;
        // `car=<tick>,<dx>,<dy>,<vx>,<vy>[,d]`: from that tick a car drives with that velocity, first at (dx, dy) from the
        // zombie's start; `d`: the player stand-in drives it with the engine on
        String[] carSpec = null;
        // `rhit=<tick>,<body part>,<gun>,<crit chance>,<damage>[;...]`: before that tick a bullet of the player stand-in; body
        // part 11: the zombie is not under the reticle
        java.util.List<String[]> bullets = new java.util.ArrayList<>();
        // `drop=<tick>,<z>`: before that tick the zombie is at that height; `fake=<tick>`: it pretends to be dead
        String[] drop = null;
        int fakeTick = -1;
        java.util.Map<Integer, String> bumps = new java.util.HashMap<>();
        for (int i = 6; i < p.length; i++) {
            String[] kv = p[i].split("=");
            String[] v = kv[1].split(",");
            if (kv[0].equals("at")) {
                zx = Float.parseFloat(v[0]);
                zy = Float.parseFloat(v[1]);
            } else if (kv[0].equals("thump")) {
                thumpTick = Integer.parseInt(v[0]);
                thumpX = Integer.parseInt(v[1]);
                thumpY = Integer.parseInt(v[2]);
            } else if (kv[0].equals("thumpobj")) {
                thumpObjTick = Integer.parseInt(v[0]);
                thumpObjX = Integer.parseInt(v[1]);
                thumpObjY = Integer.parseInt(v[2]);
            } else if (kv[0].equals("walk")) {
                walkTick = Integer.parseInt(v[0]);
                walkX = Integer.parseInt(v[1]);
                walkY = Integer.parseInt(v[2]);
            } else if (kv[0].equals("barricade")) {
                planks = Integer.parseInt(v[0]);
                opposite = Integer.parseInt(v[1]);
                if (v.length > 2) plankHealth = Integer.parseInt(v[2]);
            } else if (kv[0].equals("metal")) {
                metalKind = Integer.parseInt(v[0]);
                metalOpp = Integer.parseInt(v[1]);
                if (v.length > 2) metalHealth = Integer.parseInt(v[2]);
            } else if (kv[0].equals("chunks")) {
                blockX = Integer.parseInt(v[0]);
                blockY = Integer.parseInt(v[1]);
            } else if (kv[0].equals("bump")) {
                String[] pairs = kv[1].split(",");
                for (int j = 0; j < pairs.length; j += 2) bumps.put(Integer.parseInt(pairs[j]), pairs[j + 1]);
            } else if (kv[0].equals("see")) {
                see = true;
            } else if (kv[0].equals("ragdoll")) {
                ragdoll = true;
            } else if (kv[0].equals("shot")) {
                shot = v;
            } else if (kv[0].equals("boom")) {
                boom = v;
            } else if (kv[0].equals("rhit")) {
                for (String b : kv[1].split(";")) bullets.add(b.split(","));
            } else if (kv[0].equals("drop")) {
                drop = v;
            } else if (kv[0].equals("fake")) {
                fakeTick = Integer.parseInt(v[0]);
            } else if (kv[0].equals("car")) {
                carSpec = v;
            } else if (kv[0].equals("hurt")) {
                hurt = Float.parseFloat(v[0]);
            } else if (kv[0].equals("corpse")) {
                corpseX = Float.parseFloat(v[0]);
                corpseY = Float.parseFloat(v[1]);
                if (v.length > 2) eaters = Integer.parseInt(v[2]);
            } else if (kv[0].equals("open")) {
                open = true;
            } else if (kv[0].equals("lock")) {
                lockOverride = Integer.parseInt(v[0]);
            } else if (kv[0].equals("objdmg")) {
                objDmg = Integer.parseInt(v[0]);
            } else if (kv[0].equals("glass")) {
                glass = true;
            } else if (kv[0].equals("move")) {
                for (int k = 0; k < v.length; k += 3) {
                    moves.put(Integer.parseInt(v[k]), new float[] {Float.parseFloat(v[k + 1]), Float.parseFloat(v[k + 2])});
                }
            } else if (kv[0].equals("speed")) {
                speed = Integer.parseInt(v[0]);
            } else if (kv[0].equals("strength")) {
                strength = Integer.parseInt(v[0]);
            } else if (kv[0].equals("cognition")) {
                cognition = Integer.parseInt(v[0]);
            } else if (kv[0].equals("fencethumpers")) {
                fenceThumpers = Integer.parseInt(v[0]);
            } else if (kv[0].equals("fencedmg")) {
                fenceDmgMult = Float.parseFloat(v[0]);
            } else if (kv[0].equals("crowd")) {
                crowd = Integer.parseInt(v[0]);
                crowdX = Float.parseFloat(v[1]);
                crowdY = Float.parseFloat(v[2]);
            } else if (kv[0].equals("sqzombies")) {
                sqZombieSpecs.add(new int[] {Integer.parseInt(v[0]), Integer.parseInt(v[1]), Integer.parseInt(v[2])});
            } else if (kv[0].equals("attackers")) {
                attackers = Integer.parseInt(v[0]);
                attackersX = Float.parseFloat(v[1]);
                attackersY = Float.parseFloat(v[2]);
            } else {
                throw new IllegalArgumentException(spec);
            }
        }
        long seed = Long.parseLong(p[1]);
        int ticks = Integer.parseInt(p[2]);
        float dx = Float.parseFloat(p[3]);
        float dy = Float.parseFloat(p[4]);
        // `hit<N>[,<M>...][@<weapon>[@<damageSplit>[@<flags>]]]`: like force, and at tick N (and M, ...) the player stand-in hits
        // the zombie through `IsoZombie.Hit(weapon, player, damageSplit, false, 1.0f, false)` with the item of that script
        // (default Base.BaseballBat, 1.0); flags: `c` = the wielder's critical hit is set before the hit, `e` = not forced
        String[] hm = p[5].split("@");
        java.util.Set<Integer> hitTicks = new java.util.HashSet<>();
        if (hm[0].startsWith("hit")) for (String t : hm[0].substring(3).split(",")) hitTicks.add(Integer.parseInt(t));
        String hitWeapon = hm.length > 1 ? hm[1] : "Base.BaseballBat";
        float hitSplit = hm.length > 2 ? Float.parseFloat(hm[2]) : 1.0f;
        String hitFlags = hm.length > 3 ? hm[3] : "";
        // flag `e`: the zombie is not forced to target the player (it keeps eating its corpse)
        boolean force = p[5].equals("force") || (p[5].startsWith("hit") && !hitFlags.contains("e"));
        if (!ActionContextProbe.chunksLoaded) {
            ActionContextProbe.loadChunks(cell);
            ActionContextProbe.chunksLoaded = true;
            ServerLOS.init();
        }
        java.util.Map<String, Integer> saved = new java.util.LinkedHashMap<>();
        for (java.util.Map.Entry<String, Integer> e : ActionContextProbe.BASE.entrySet()) {
            Object opt = ActionContextProbe.g(SandboxOptions.instance.lore, Character.toLowerCase(e.getKey().charAt(0)) + e.getKey().substring(1));
            saved.put(e.getKey(), (Integer) opt.getClass().getMethod("getValue").invoke(opt));
            ActionContextProbe.setOption(opt, e.getValue());
        }
        // loaded as the server loads them (in single-player mode the tiles are not placed headless)
        loadBlock(cell, blockX, blockY);
        out.println("SCENARIO " + spec);
        ActionContextProbe.options(out);
        // single-player: no dedicated server, one local player with a chunk map around it
        GameServer.server = false;
        IsoPlayer.numPlayers = 1;
        IsoChunkMap cm = new IsoChunkMap(cell);
        cm.playerId = 0;
        cm.ignore = false;
        cm.worldX = blockX + 1;
        cm.worldY = blockY;
        IsoChunk[] arr = (IsoChunk[]) ActionContextProbe.g(cm, "chunksSwapA");
        int w = IsoChunkMap.chunkGridWidth;
        ServerMap sm = ServerMap.instance;
        for (int wx = blockX; wx <= blockX + 1; wx++) {
            for (int wy = blockY; wy <= blockY + 1; wy++) {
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
        if (thumpTick >= 0 || thumpObjTick >= 0) itemTextures();
        int savedFenceThumpers = SandboxOptions.instance.lore.fenceThumpersRequired.getValue();
        double savedFenceDmgMult = SandboxOptions.instance.lore.fenceDamageMultiplier.getValue();
        if (strength >= 0) ActionContextProbe.setOption(SandboxOptions.instance.lore.strength, strength);
        if (speed >= 0) ActionContextProbe.setOption(SandboxOptions.instance.lore.speed, speed);
        if (cognition >= 0) {
            ActionContextProbe.setOption(SandboxOptions.instance.lore.cognition, cognition);
            // Single-player WeatherFxMask.init() populates playerMasks; headless ServerHarness skips it,
            // which would abort IsoDoor.ToggleDoorActual at forceMaskUpdateAll() before openSprite/RecalcAllWithNeighbours.
            zombie.iso.weather.fx.WeatherFxMask.PlayerFxMask[] masks =
                (zombie.iso.weather.fx.WeatherFxMask.PlayerFxMask[]) ActionContextProbe.g(zombie.iso.weather.fx.WeatherFxMask.class, "playerMasks");
            for (int mi = 0; mi < masks.length; mi++) {
                if (masks[mi] == null) masks[mi] = new zombie.iso.weather.fx.WeatherFxMask.PlayerFxMask();
            }
        }
        if (fenceThumpers >= 0) ActionContextProbe.setOption(SandboxOptions.instance.lore.fenceThumpersRequired, fenceThumpers);
        if (fenceDmgMult >= 0) SandboxOptions.instance.lore.fenceDamageMultiplier.setValue(fenceDmgMult);
        // the crowd before the player: its draws and object ids are not in the scenario's sequence
        java.util.List<IsoZombie> crowdZombies = new java.util.ArrayList<>();
        for (int i = 0; i < crowd; i++) {
            IsoZombie c = new IsoZombie(cell);
            c.setX(crowdX);
            c.setY(crowdY);
            c.setZ(0);
            cell.getZombieList().add(c);
            crowdZombies.add(c);
        }
        java.util.List<IsoZombie> sqZombies = new java.util.ArrayList<>();
        for (int[] sz : sqZombieSpecs) {
            IsoGridSquare zsq = cell.getGridSquare(sz[1], sz[2], 0);
            for (int i = 0; i < sz[0]; i++) {
                IsoZombie c = new IsoZombie(cell);
                c.setCurrent(zsq);
                c.setMovingSquareNow();
                c.setX(sz[1] + 0.5f);
                c.setY(sz[2] + 0.5f);
                c.setZ(0);
                cell.getZombieList().add(c);
                sqZombies.add(c);
            }
        }
        java.util.List<IsoZombie> attackerZombies = new java.util.ArrayList<>();
        for (int i = 0; i < attackers; i++) {
            IsoZombie a = new IsoZombie(cell);
            IsoGridSquare asq = cell.getGridSquare((int) Math.floor(attackersX), (int) Math.floor(attackersY), 0);
            a.setCurrent(asq);
            a.setMovingSquareNow();
            a.setX(attackersX);
            a.setY(attackersY);
            a.setZ(0);
            attackerZombies.add(a);
        }
        // the corpse before the stand-in: its draws and object ids are not in the scenario's sequence either
        zombie.iso.objects.IsoDeadBody corpse = null;
        if (corpseX >= 0) {
            IsoPlayer other = new IsoPlayer(cell, new SurvivorDesc(), (int) corpseX, (int) corpseY, 0);
            other.setCurrent(cell.getGridSquare((int) corpseX, (int) corpseY, 0));
            other.setMovingSquareNow();
            other.setX(corpseX);
            other.setY(corpseY);
            other.setZ(0);
            corpse = new zombie.iso.objects.IsoDeadBody(other);
            for (int i = 0; i < eaters; i++) corpse.getEatingZombies().add(new IsoZombie(cell));
        }
        // the player stand-in first, so its construction draws are not in the zombie's sequence
        int px = (int) Math.floor(8280.5f + dx), py = (int) Math.floor(11670.5f + dy);
        zombie.iso.IsoMovingObject.setIDCount(0);
        IsoPlayer pl = bullets.isEmpty() ? new IsoPlayer(cell, new SurvivorDesc(), px, py, 0) : new Shooter(cell, new SurvivorDesc(), px, py, 0);
        IsoGridSquare psq = cell.getGridSquare(px, py, 0);
        pl.setCurrent(psq);
        pl.setMovingSquareNow();
        pl.setX(8280.5f + dx);
        pl.setY(11670.5f + dy);
        pl.setZ(0);
        IsoPlayer.players[0] = pl;
        cell.getObjectList().add(pl);
        IsoCamera.setCameraCharacter(pl);
        for (IsoZombie a : attackerZombies) {
            a.target = pl;
            a.getStateMachine().changeState(zombie.ai.states.AttackState.instance(), null, false);
        }
        java.lang.reflect.Field rf = RandAbstract.class.getDeclaredField("rand");
        rf.setAccessible(true);
        // PZ_RANDTRACE=1: every draw of the global Rand prints its Java stack on stderr (debug aid, not part of the oracle)
        rf.set(RandStandard.INSTANCE, System.getenv("PZ_RANDTRACE") != null ? new TraceRandom(seed) : new Random(seed));
        java.lang.reflect.Field idf = RandAbstract.class.getDeclaredField("id");
        idf.setAccessible(true);
        idf.set(RandStandard.INSTANCE, 0);
        OutfitRNG.setSeed(seed);
        if (see) {
            // the weather the body of a bitten player reads, and what a headless run never loads
            weather(true);
            for (var part : pl.getBodyDamage().getBodyParts()) {
                if (hurt >= 0) ZombieProbe.set(part, zombie.characters.BodyDamage.BodyPart.class, "health", hurt);
            }
            // the player a bite reads, as constructed (the port builds its own and the lines compare)
            var so = zombie.SandboxOptions.instance;
            StringBuilder pf = new StringBuilder("PLAYER fitness=" + pl.getPerkLevel(zombie.characters.skills.PerkFactory.Perks.Fitness) + " strength=" + pl.getPerkLevel(zombie.characters.skills.PerkFactory.Perks.Strength)
                + " weaponLevel=" + pl.getWeaponLevel() + " doShove=" + pl.isDoShove() + " aimAtFloor=" + pl.isAimAtFloor() + " fallOnFront=" + pl.isFallOnFront() + " sit=" + pl.isSitOnGround() + " god=" + pl.isGodMod()
                + " items=" + pl.getInventory().getItems().size() + " fwd=" + pl.getForwardDirection().x + "," + Math.abs(pl.getForwardDirection().y) + " look=" + pl.getLookAngleRadians() + " traits=" + pl.getCharacterTraits().getKnownTraits()
                + " mult=" + zombie.GameTime.instance.getMultiplier() + " delta=" + zombie.GameTime.instance.getTimeDelta() + " gwsslu=" + zombie.GameTime.instance.getGameWorldSecondsSinceLastUpdate()
                + " airtemp=" + zombie.iso.weather.ClimateManager.getInstance().getAirTemperatureForCharacter(pl, false) + " soundDisabled=" + zombie.core.Core.soundDisabled);
            for (String name : new String[] {"InjurySeverity", "ZombieLore.Transmission", "ZombieLore.Mortality", "RearVulnerability", "ZombieLore.ZombiesDragDown", "ZombieLore.ZombiesCrawlersDragDown",
                    "ClothingDegradation", "Nutrition", "MuscleStrainFactor", "WoundInfectionFactor"}) {
                pf.append(' ').append(name).append('=').append(so.getOptionByName(name).asConfigOption().getValueAsString());
            }
            out.println(pf);
        }
        IsoZombie z = new IsoZombie(cell);
        out.println("ZOMBIE draws=" + ActionContextProbe.g(RandStandard.INSTANCE, "id") + " vars=" + ActionContextProbe.gameVars(z) + " id=" + z.getID() + " zombieId=" + ActionContextProbe.g(z, "zombieId"));
        // the zombie's variables at construction: name, slot type and value (the port's table of the registered callbacks)
        java.util.List<String> varLines = new java.util.ArrayList<>();
        for (var slot : z.getGameVariables()) {
            // the getters of NO_READ make the animation player (getAnimationPlayer()), which the first animation frame does in
            // the game: they are not read here
            String v = NO_READ.contains(slot.getKey().toLowerCase()) ? "?" : slot.getValueString();
            if (z.hasAnimationPlayer()) { System.err.println("PLAYER MADE BY " + slot.getKey()); }
            varLines.add("VAR " + slot.getKey().toLowerCase() + " " + slot.getType() + " " + v);
        }
        java.util.Collections.sort(varLines);
        for (String l : varLines) out.println(l);
        IsoGridSquare sq = cell.getGridSquare((int) zx, (int) zy, 0);
        z.setCurrent(sq);
        z.setMovingSquareNow();
        z.setX(zx);
        z.setY(zy);
        z.setZ(0);
        cell.getObjectList().add(z);
        if (ragdoll) startRagdolls(z, pl, arr);
        IsoObject thumpObject = null;
        zombie.vehicles.BaseVehicle car = null;
        boolean thumpIsObj = false;
        zombie.iso.objects.IsoBarricade barricade = null;
        String lastObj = "";
        Runnable restoreThumped = () -> { };
        if (thumpTick >= 0) {
            for (IsoObject o : cell.getGridSquare(thumpX, thumpY, 0).getSpecialObjects()) {
                if (o instanceof zombie.iso.objects.IsoDoor || o instanceof zombie.iso.objects.IsoWindow) thumpObject = o;
            }
            restoreThumped = snapshot(cell, thumpObject, false);
            if (open) ZombieProbe.set(thumpObject, zombie.iso.objects.IsoWindow.class, "open", true);
            if (lockOverride >= 0) {
                boolean lk = lockOverride != 0;
                if (thumpObject instanceof zombie.iso.objects.IsoDoor d) {
                    ZombieProbe.set(d, zombie.iso.objects.IsoDoor.class, "locked", lk);
                    if (!lk) ZombieProbe.set(d, zombie.iso.objects.IsoDoor.class, "lockedByKey", false);
                } else if (thumpObject instanceof zombie.iso.objects.IsoWindow win) {
                    ZombieProbe.set(win, zombie.iso.objects.IsoWindow.class, "locked", lk);
                    if (!lk) ZombieProbe.set(win, zombie.iso.objects.IsoWindow.class, "permaLocked", false);
                }
            }
            if (glass && thumpObject instanceof zombie.iso.objects.IsoWindow win) {
                int gx = thumpX, gy = thumpY;
                if (win.getNorth()) { if (zy >= thumpY) gy = thumpY - 1; }
                else { if (zx >= thumpX) gx = thumpX - 1; }
                IsoGridSquare gsq = cell.getGridSquare(gx, gy, 0);
                if (gsq != null) {
                    zombie.iso.objects.IsoBrokenGlass bg = new zombie.iso.objects.IsoBrokenGlass(cell);
                    bg.square = gsq;
                    bg.sprite = zombie.iso.sprite.IsoSpriteManager.instance.getSprite("brokenglass_1_0");
                    gsq.AddSpecialObject(bg);
                    gsq.RecalcProperties();
                }
            }
            if (planks > 0) {
                barricade = zombie.iso.objects.IsoBarricade.AddBarricadeToObject((zombie.iso.objects.interfaces.BarricadeAble) thumpObject, opposite == 1);
                for (int i = 0; i < planks; i++) barricade.addPlank((zombie.characters.IsoGameCharacter) null, (zombie.inventory.InventoryItem) null);
                if (plankHealth >= 0) barricade.setHealth(plankHealth);
            }
            if (metalKind > 0) {
                barricade = zombie.iso.objects.IsoBarricade.AddBarricadeToObject((zombie.iso.objects.interfaces.BarricadeAble) thumpObject, metalOpp == 1);
                if (metalKind == 1) barricade.addMetal((zombie.characters.IsoGameCharacter) null, (zombie.inventory.InventoryItem) null);
                else barricade.addMetalBar((zombie.characters.IsoGameCharacter) null, (zombie.inventory.InventoryItem) null);
                if (metalHealth >= 0) barricade.setHealth(metalHealth);
            }
            out.println("OBJECT " + thumpObject.getClass().getSimpleName() + " " + thumpX + "," + thumpY + " strength=" + z.strength + " cognition=" + z.cognition);
        } else if (thumpObjTick >= 0) {
            IsoGridSquare tsq = cell.getGridSquare(thumpObjX, thumpObjY, 0);
            for (int oi = 0; oi < tsq.getObjects().size(); oi++) {
                IsoObject o = tsq.getObjects().get(oi);
                if (o.getClass() == IsoObject.class
                    && (zombie.iso.BrokenFences.getInstance().isBreakableObject(o)
                        || zombie.iso.BentFences.getInstance().isUnbentObject(o))) {
                    thumpObject = o;
                    break;
                }
            }
            if (thumpObject == null) throw new IllegalStateException("no breakable/bendable fence on " + thumpObjX + "," + thumpObjY);
            thumpIsObj = true;
            restoreThumped = snapshot(cell, thumpObject, true);
            if (objDmg >= 0) thumpObject.setDamage((short) objDmg);
            out.println("OBJECT " + thumpObject.getClass().getSimpleName() + " " + thumpObjX + "," + thumpObjY + " strength=" + z.strength + " cognition=" + z.cognition);
        }
        if (see) {
            couldSee(cell, blockX, blockY, true);
            // a bite's sounds and voice need the FMOD banks a headless run does not load: the stand-in's emitter is the
            // game's own dummy one
            ZombieProbe.set(pl, zombie.characters.IsoGameCharacter.class, "emitter", new zombie.characters.DummyCharacterSoundEmitter(pl));
        }
        if (corpse != null) {
            ZombieProbe.set(z, IsoZombie.class, "checkForCorpseTimer", 0.0f);
            out.println("BODY x=" + corpse.getX() + " y=" + corpse.getY() + " z=" + corpse.getZ() + " zombie=" + corpse.isZombie() + " eating=" + corpse.getEatingZombies().size()
                + " square=" + (corpse.getSquare() != null && corpse.getSquare().getDeadBody() == corpse));
        }
        String lastPlayer = "";
        Object pfb = z.getPathFindBehavior2();
        java.util.Set<zombie.iso.objects.IsoDeadBody> seenCorpses = java.util.Collections.newSetFromMap(new java.util.IdentityHashMap<>());
        if (corpse != null) seenCorpses.add(corpse);
        int prev = (Integer) ActionContextProbe.g(RandStandard.INSTANCE, "id");
        for (int n = 1; n <= ticks; n++) {
            curTick = n;
            if (force && !(see && pl.isDead())) {
                z.setTarget(pl);
                ZombieProbe.set(z, IsoZombie.class, "timeSinceSeenFlesh", 0.0f);
            }
            if (see) ZombieProbe.set(z, IsoZombie.class, "targetSeenTime", 1.0f);
            if (hitTicks.contains(n)) {
                try {
                    zombie.inventory.types.HandWeapon bat = (zombie.inventory.types.HandWeapon) zombie.inventory.InventoryItemFactory.CreateItem(hitWeapon);
                    pl.setCriticalHit(hitFlags.contains("c"));
                    if (hitFlags.contains("k") && n == java.util.Collections.min(hitTicks)) z.setBecomeCrawler(true); // forced (first hit only): shouldBecomeCrawler returns true without its draw
                    if (System.getenv("PZ_HITINFO") != null) {
                        System.err.println("HITINFO shovingMod=" + pl.getShovingMod() + " strongTrait=" + pl.getCharacterTraits().get(zombie.scripting.objects.CharacterTrait.STRONG)
                            + " weakTrait=" + pl.getCharacterTraits().get(zombie.scripting.objects.CharacterTrait.WEAK) + " endurance=" + pl.getStats().get(zombie.characters.CharacterStat.ENDURANCE)
                            + " knockbackAttackMod=" + ActionContextProbe.g(pl, "knockbackAttackMod") + " doShove=" + pl.isDoShove() + " aimAtFloor=" + pl.isAimAtFloor() + " crit=" + pl.isCriticalHit()
                            + " weaponLevel=" + pl.getWeaponLevel() + " bothHands=" + pl.isItemInBothHands(bat) + " twoHand=" + bat.isTwoHandWeapon() + " ranged=" + bat.isRanged()
                            + " staggerMod=" + bat.getStaggerBackTimeMod(pl, z) + " splat=" + bat.isSplatBloodOnNoDeath() + " knockback=" + bat.isKnockBackOnNoDeath() + " crit=" + bat.getCriticalDamageMultiplier()
                            + " hasSharp=" + bat.hasSharpness() + " sharp=" + bat.getSharpness() + " sharpMult=" + bat.getSharpnessMultiplier() + " cond=" + bat.getCondition() + "/" + bat.getConditionMax() + " zhitReaction=" + pl.getVariableString("ZombieHitReaction") + " zdir=" + z.getForwardDirection().x + "," + z.getForwardDirection().y + " hitTime=" + z.getHitTime()
                            + " fwd=" + pl.getForwardDirection().x + "," + pl.getForwardDirection().y + " invulnerable=" + z.isInvulnerable());
                    }
                    float dmg = z.Hit(bat, pl, hitSplit, false, 1.0f, false);
                    out.println("HIT damage=" + dmg + " hp=" + z.getHealth() + " dead=" + z.isDead() + " knockedDown=" + z.isKnockedDown() + " staggerBack=" + z.isStaggerBack() + " hitReaction=" + z.getHitReaction());
                } catch (Throwable t) {
                    out.println("HIT-ERR " + t);
                    t.printStackTrace(System.err);
                }
            }
            if (n == thumpTick || n == thumpObjTick) z.setThumpTarget((zombie.iso.objects.interfaces.Thumpable) thumpObject);
            float[] to = moves.get(n);
            if (to != null) {
                pl.setCurrent(cell.getGridSquare((int) Math.floor(to[0]), (int) Math.floor(to[1]), 0));
                pl.setMovingSquareNow();
                pl.setX(to[0]);
                pl.setY(to[1]);
            }
            if (bumps.containsKey(n)) z.setBumpType(bumps.get(n));
            if (n == walkTick) {
                // a straight walk to a sound: the path finder's turn the line would ask for is forced off
                z.pathToSound(walkX, walkY, 0);
                z.setVariable("bPathfind", false);
                z.setMoving(true);
            }
            if (ragdoll) {
                z.setAlphaAndTarget(0, 1.0f);
                for (int i = 0; i < 3; i++) zombie.core.physics.Bullet.stepSimulation(0.01f, 0, 0.0f);
                var ws = zombie.core.physics.WorldSimulation.instance;
                ZombieProbe.set(ws, ws.getClass(), "bulletFrameNo", ws.getBulletFrameNo() + 1);
            }
            if (shot != null && n == Integer.parseInt(shot[0])) shoot(z, pl, shot);
            if (boom != null && n == Integer.parseInt(boom[0])) explode(out, z, pl, boom, n);
            for (String[] b : bullets) if (n == Integer.parseInt(b[0])) bullet(out, z, pl, b, n);
            if (drop != null && n == Integer.parseInt(drop[0])) {
                z.setZ(Float.parseFloat(drop[1]));
                z.setCurrentSquareFromPosition(z.getX(), z.getY(), z.getZ());
            }
            if (n == fakeTick) z.setFakeDead(true);
            if (carSpec != null && n >= Integer.parseInt(carSpec[0])) {
                if (car == null) car = makeCar(cell, pl, carSpec);
                drive(cell, car, carSpec, n, zx, zy);
                // the zombies breakingObjects finds: the scenario's always
                if (car.shouldCollideWithCharacters()) z.setVehicle4TestCollision(car);
            }
            z.preupdate();
            z.update();
            z.postupdate();
            int draws = (Integer) ActionContextProbe.g(RandStandard.INSTANCE, "id");
            out.println("T " + n + " draws=" + (draws - prev) + " ctx=" + z.getActionContext().getCurrentStateName()
                + " child=" + ActionContextProbe.list(z.getActionContext().getChildStates(s -> s))
                + " ai=" + (z.getCurrentState() == null ? "null" : z.getCurrentState().getClass().getSimpleName())
                + " x=" + z.getX() + " y=" + z.getY() + " dir=" + z.getDir()
                + " fwd=" + z.getForwardDirection().x + "," + z.getForwardDirection().y
                + " look=" + z.getLookAngleRadians() + " hp=" + z.getHealth()
                + " target=" + (z.getTarget() == null ? "-" : "player") + " php=" + pl.getHealth()
                + " goal=" + ActionContextProbe.g(pfb, "goal")
                + " " + vars(z));
            prev = draws;
            if (ragdoll) out.println("RAG T " + n + " " + ragdollState(z));
            if (drop != null || fakeTick >= 0) {
                out.println("FALL T " + n + " z=" + z.getZ() + " falling=" + z.isFalling() + " time=" + z.getFallTime() + " speed=" + z.getLastFallSpeed()
                    + " square=" + (z.getCurrentSquare() == null ? "-" : "" + z.getCurrentSquare().getZ()) + " fake=" + z.isFakeDead()
                    + " type=" + ActionContextProbe.g(z, "crawlerType") + " crawling=" + z.isCrawling() + " crawler=" + z.isBecomeCrawler()
                    + " panic=" + pl.getStats().get(zombie.characters.CharacterStat.PANIC));
            }
            if (car != null) {
                Object contacts = ActionContextProbe.g(car, "pedestrianContacts");
                ((zombie.vehicles.VehiclePedestrianContactTracking) contacts).postUpdate(car, null);
                out.println("CAR T " + n + " persistent=" + car.isPersistentContact(z) + " collision=" + z.isVehicleCollision() + " under=" + z.isUnderVehicle()
                    + " hitDir=" + z.getHitDir().x + "," + z.getHitDir().y + " hitForce=" + z.getHitForce() + " behind=" + z.isHitFromBehind()
                    + " unbalanced=" + z.getUnbalancedLevel() + " crawler=" + z.isBecomeCrawler() + " kills=" + pl.getZombieKills());
            }
            // the player and what the zombie eats, printed when they change
            if (see) {
                String line = playerState(z, pl, corpse);
                if (!line.equals(lastPlayer)) out.println("PL T " + n + " " + line);
                lastPlayer = line;
            }
            // the thumped object and the zombie's thump fields, printed when they change
            if (thumpObject != null) {
                String obj = objectState(z, thumpObject);
                if (barricade != null) obj += barricadeState(barricade, metalKind > 0);
                if (!obj.equals(lastObj)) out.println("OBJ T " + n + " " + obj);
                lastObj = obj;
            }
            // a corpse the zombie left on the squares around it (`die()` -> `becomeCorpse()`), printed once when it appears
            for (zombie.iso.objects.IsoDeadBody body : corpses(cell)) {
                if (seenCorpses.add(body)) out.println(corpseLine(n, body));
            }
            // the game ticks no zombie that left its corpse
            if (ragdoll && !seenCorpses.isEmpty()) break;
            // PZ_DBG=<from>:<to>: the movement internals of those ticks on stderr (debug aid, not part of the oracle)
            String dbg = System.getenv("PZ_DBG");
            if (dbg != null) {
                String[] r = dbg.split(":");
                if (n >= Integer.parseInt(r[0]) && n <= Integer.parseInt(r[1])) {
                    System.err.println("DBG " + n + " x=" + z.getX() + " y=" + z.getY() + " nx=" + z.getNextX() + " ny=" + z.getNextY()
                        + " lx=" + z.getLastX() + " ly=" + z.getLastY() + " tx=" + ActionContextProbe.g(pfb, "targetX") + " ty=" + ActionContextProbe.g(pfb, "targetY")
                        + " updating=" + z.isAnimationUpdatingThisFrame() + " path2=" + (z.getPath2() != null)
                        + " impulse=" + z.getImpulsex() + "," + z.getImpulsey() + " cur=" + (z.getCurrentSquare() != null) + " last=" + (z.getLastSquare() != null));
                }
            }
        }
        // a thump scenario ends with the squares around the object: their matrices (a removed door recalculates them) and
        // their objects
        if (thumpObject != null) {
            int cx0 = thumpIsObj ? thumpObjX : thumpX;
            int cy0 = thumpIsObj ? thumpObjY : thumpY;
            for (int oy = cy0 - 2; oy <= cy0 + 2; oy++) {
                for (int ox = cx0 - 2; ox <= cx0 + 2; ox++) {
                    IsoGridSquare s = cell.getGridSquare(ox, oy, 0);
                    if (s == null) continue;
                    StringBuilder objects = new StringBuilder();
                    for (int i = 0; i < s.getObjects().size(); i++) objects.append(' ').append(s.getObjects().get(i).getClass().getSimpleName());
                    out.println("SQ " + ox + "," + oy + " c=" + Integer.toHexString((Integer) ActionContextProbe.g(s, "collideMatrix"))
                        + " p=" + Integer.toHexString((Integer) ActionContextProbe.g(s, "pathMatrix"))
                        + " v=" + Integer.toHexString((Integer) ActionContextProbe.g(s, "visionMatrix")) + objects);
                    if (thumpIsObj) {
                        StringBuilder sprs = new StringBuilder();
                        for (int i = 0; i < s.getObjects().size(); i++) {
                            var sp = s.getObjects().get(i).getSprite();
                            sprs.append(' ').append(sp == null || sp.getName() == null ? "-" : sp.getName());
                        }
                        out.println("SQS " + ox + "," + oy + sprs);
                    }
                }
            }
        }
        if (glass && !see) {
            StringBuilder zb = new StringBuilder("ZBLOOD");
            for (int i = 0; i < zombie.characterTextures.BloodBodyPartType.MAX.index(); i++) {
                zb.append(' ').append(Math.round(z.getHumanVisual().getBlood(zombie.characterTextures.BloodBodyPartType.FromIndex(i)) * 255.0f));
            }
            out.println(zb);
            out.println("OUTFIT " + OutfitRNG.Next(1000000));
        }
        // where the outfit generator stands (the blood draws on the player and on the zombie)
        if (see || !bullets.isEmpty()) out.println("OUTFIT " + OutfitRNG.Next(1000000));
        out.println("END " + spec + " draws=" + ActionContextProbe.g(RandStandard.INSTANCE, "id"));
        cell.getObjectList().remove(z);
        if (car != null) {
            for (IsoChunk ch : arr) if (ch != null) ch.vehicles.remove(car);
        }
        if (ragdoll) {
            z.releaseRagdollController();
            z.releaseBallisticsTarget();
            z.legsSprite.modelSlot = null;
            IsoPlayer.setInstance(null);
        }
        // the corpse (an `IsoDeadBody` on a square's static moving objects, counted by `CorpseCount`) goes with the scenario
        for (zombie.iso.objects.IsoDeadBody body : corpses(cell)) {
            body.removeFromWorld();
            body.getSquare().getStaticMovingObjects().remove(body);
        }
        if (corpse != null && corpse.getSquare().getStaticMovingObjects().contains(corpse)) {
            // the scenario's own corpse may lie farther off
            corpse.removeFromWorld();
            corpse.getSquare().getStaticMovingObjects().remove(corpse);
        }
        // leave no trace for the next scenario of this JVM: the zombie is in the moving-object list of every square it
        // stood on or moved from, and a rustled bush keeps its `objectRenderEffects` (the headless world never updates it)
        sq.getMovingObjects().remove(z);
        for (IsoGridSquare s2 : new IsoGridSquare[] {z.getCurrentSquare(), z.getLastSquare(), z.getMovingSquare()}) {
            if (s2 != null) s2.getMovingObjects().remove(z);
        }
        if (see) {
            couldSee(cell, blockX, blockY, false);
            weather(false);
        }
        // the squares of the scenario's chunk block; the moved player stand-in leaves them too
        for (int cx = blockX * 8; cx < blockX * 8 + 16; cx++) {
            for (int cy = blockY * 8; cy < blockY * 8 + 16; cy++) {
                for (int cz = 0; cz < 8; cz++) {
                    IsoGridSquare s3 = cell.getGridSquare(cx, cy, cz);
                    if (s3 == null) continue;
                    s3.getMovingObjects().remove(z);
                    s3.getMovingObjects().remove(pl);
                    for (int oi = 0; oi < s3.getObjects().size(); oi++) {
                        IsoObject o3 = s3.getObjects().get(oi);
                        if (o3.getObjectRenderEffects() != null) ZombieProbe.set(o3, IsoObject.class, "objectRenderEffects", null);
                    }
                }
            }
        }
        restoreThumped.run();
        // the world sounds a thump or a smash added go with the scenario
        zombie.WorldSoundManager.instance.soundList.clear();
        for (IsoChunk ch : arr) {
            if (ch != null) ch.soundList.clear();
        }
        cell.getZombieList().removeAll(crowdZombies);
        cell.getZombieList().removeAll(sqZombies);
        for (IsoZombie a : sqZombies) {
            if (a.getCurrentSquare() != null) a.getCurrentSquare().getMovingObjects().remove(a);
        }
        for (IsoZombie a : attackerZombies) {
            if (a.getCurrentSquare() != null) a.getCurrentSquare().getMovingObjects().remove(a);
        }
        cell.getObjectList().remove(pl);
        psq.getMovingObjects().remove(pl);
        IsoPlayer.players[0] = null;
        cell.chunkMap[0] = null;
        GameServer.server = true;
        ActionContextProbe.setOption(SandboxOptions.instance.lore.fenceThumpersRequired, savedFenceThumpers);
        SandboxOptions.instance.lore.fenceDamageMultiplier.setValue(savedFenceDmgMult);
        for (java.util.Map.Entry<String, Integer> e : saved.entrySet()) {
            ActionContextProbe.setOption(ActionContextProbe.g(SandboxOptions.instance.lore, Character.toLowerCase(e.getKey().charAt(0)) + e.getKey().substring(1)), e.getValue());
        }
    }

    /** A car no Bullet body stands for: its box and its velocity are what a character on foot meets. */
    static zombie.vehicles.BaseVehicle makeCar(IsoCell cell, IsoPlayer pl, String[] spec) throws Exception {
        var rand = RandAbstract.class.getDeclaredField("rand");
        var id = RandAbstract.class.getDeclaredField("id");
        rand.setAccessible(true);
        id.setAccessible(true);
        // the car's own draws are not in the zombie's sequence
        Object[] before = {rand.get(RandStandard.INSTANCE), id.get(RandStandard.INSTANCE)};
        rand.set(RandStandard.INSTANCE, new Random(0));
        var car = new zombie.vehicles.BaseVehicle(cell);
        car.setScript("Base.CarNormal");
        car.setMass(1000);
        rand.set(RandStandard.INSTANCE, before[0]);
        id.set(RandStandard.INSTANCE, before[1]);
        java.lang.reflect.Field uf = Class.forName("sun.misc.Unsafe").getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        var controller = (zombie.core.physics.CarController) ((sun.misc.Unsafe) uf.get(null)).allocateInstance(zombie.core.physics.CarController.class);
        controller.isEnable = true;
        ZombieProbe.set(car, zombie.vehicles.BaseVehicle.class, "physics", controller);
        for (var w : car.wheelInfo) w.suspensionLength = 0.2f;
        if (spec.length > 5) {
            car.getPassenger(0).character = pl;
            car.getEngine();
            var engine = zombie.vehicles.BaseVehicle.class.getDeclaredMethod("getVehicleEngine");
            engine.setAccessible(true);
            ZombieProbe.set(engine.invoke(car), zombie.vehicles.VehicleEngine.class, "state", zombie.vehicles.BaseVehicle.engineStateTypes.Running);
            if (!car.isEngineRunning()) throw new IllegalStateException("car: the engine is off");
        }
        return car;
    }

    static void drive(IsoCell cell, zombie.vehicles.BaseVehicle car, String[] spec, int n, float zx, float zy) throws Exception {
        float t = 0.03f * (float) (n - Integer.parseInt(spec[0]));
        float vx = Float.parseFloat(spec[3]), vy = Float.parseFloat(spec[4]);
        car.setX(zx + Float.parseFloat(spec[1]) + vx * t);
        car.setY(zy + Float.parseFloat(spec[2]) + vy * t);
        car.setZ(0);
        car.jniTransform.origin.set(car.getX() - 32 * 256, 0.5f, car.getY() - 45 * 256);
        car.jniTransform.basis.identity();
        car.jniLinearVelocity.set(vx, 0, vy);
        car.setSpeedKmHour((Math.abs(vx) + Math.abs(vy)) * 3.6f);
        car.polyDirty = true;
        IsoChunk on = cell.getChunkForGridSquare((int) Math.floor(car.getX()), (int) Math.floor(car.getY()), 0);
        if (car.chunk != on) {
            if (car.chunk != null) car.chunk.vehicles.remove(car);
            if (on != null) on.vehicles.add(car);
            car.chunk = on;
        }
    }

    static boolean physics;

    /** The single-player game's physics around the block, once per JVM, and a model slot for the zombie as if it were drawn. */
    static void startRagdolls(IsoZombie z, IsoPlayer pl, IsoChunk[] chunks) throws Exception {
        if (!physics) {
            physics = true;
            zombie.core.physics.Bullet.init();
            zombie.scripting.objects.RagdollScript.toBullet(false);
            zombie.core.physics.Bullet.initWorld(32, 45, 33, 46, 32 * 256, 45 * 256, false);
            zombie.core.physics.Bullet.activateChunkMap(0, 1034 - 6, 1458 - 6, 13);
            var ws = zombie.core.physics.WorldSimulation.instance;
            ws.created = true;
            ws.offsetX = 32 * 256;
            ws.offsetY = 45 * 256;
            for (IsoChunk ch : chunks) {
                if (ch == null) continue;
                zombie.core.physics.Bullet.setChunkMinMaxLevel(ch.wx, ch.wy, ch.getMinLevel(), ch.getMaxLevel());
                for (int level = ch.getMinLevel(); level <= ch.getMaxLevel(); level++) ch.checkPhysicsLater(level);
            }
            if (!zombie.characters.RagdollBuilder.instance.Initialize()) throw new IllegalStateException("RagdollBuilder.Initialize");
        }
        IsoPlayer.setInstance(pl);
        ZombieProbe.set(z, zombie.iso.IsoObject.class, "isSceneCulled", false);
        var model = zombie.core.skinnedmodel.ModelManager.instance.getBodyModel(z);
        var instance = new zombie.core.skinnedmodel.model.ModelInstance().init(model, z, z.getAnimationPlayer());
        z.legsSprite.modelSlot = new zombie.core.skinnedmodel.ModelManager.ModelSlot(0, instance, z);
        z.legsSprite.modelSlot.active = true;
        if (!z.hasActiveModel()) throw new IllegalStateException("no active model");
    }

    /** IsoTrap.explosion of the zombie's square; the body part is the scenario's, the original draws it from its own Random. */
    static void explode(java.io.PrintStream out, IsoZombie z, IsoPlayer pl, String[] boom, int n) throws Exception {
        var rand = RandAbstract.class.getDeclaredField("rand");
        var id = RandAbstract.class.getDeclaredField("id");
        rand.setAccessible(true);
        id.setAccessible(true);
        // the device's own draws are not in the zombie's sequence
        Object[] before = {rand.get(RandStandard.INSTANCE), id.get(RandStandard.INSTANCE)};
        rand.set(RandStandard.INSTANCE, new Random(0));
        var weapon = (zombie.inventory.types.HandWeapon) zombie.inventory.InventoryItemFactory.CreateItem(boom[2]);
        rand.set(RandStandard.INSTANCE, before[0]);
        id.set(RandStandard.INSTANCE, before[1]);
        var q = z.getCurrentSquare();
        weapon.setAttackTargetSquare(zombie.iso.IsoWorld.instance.currentCell.getGridSquare(
            q.getX() + Integer.parseInt(boom[3]), q.getY() + Integer.parseInt(boom[4]), q.getZ()));
        var trap = new zombie.iso.objects.IsoTrap(zombie.iso.IsoWorld.instance.currentCell);
        ZombieProbe.set(trap, trap.getClass(), "weapon", weapon);
        ZombieProbe.set(trap, trap.getClass(), "attacker", pl);
        trap.setExplosionPower(boom.length > 5 ? Integer.parseInt(boom[5]) : weapon.getExplosionPower());
        trap.setExtraDamage(weapon.getExtraDamage());
        if (!q.getMovingObjects().contains(z)) throw new IllegalStateException("boom: the zombie is not on its square's list");
        var m = trap.getClass().getDeclaredMethod("explosion", zombie.iso.IsoGridSquare.class);
        m.setAccessible(true);
        m.invoke(trap, q);
        var target = z.getBallisticsTarget();
        if (target != null) target.getCombatDamageData().bodyPart = zombie.core.physics.RagdollBodyPart.values()[Integer.parseInt(boom[1])];
        out.println("BOOM T " + n + " health=" + z.getHealth() + " reaction=" + z.getHitReaction() + " knockedDown=" + z.isKnockedDown() + " staggerBack=" + z.isStaggerBack() + " draws=" + id.get(RandStandard.INSTANCE));
    }

    /** CombatManager.attackCollisionCheck of a bullet that hits: processHit, applyRangeHitLocationDamage's blood, Hit. */
    static void bullet(PrintStream out, IsoZombie z, IsoPlayer pl, String[] b, int n) throws Exception {
        var rand = RandAbstract.class.getDeclaredField("rand");
        var id = RandAbstract.class.getDeclaredField("id");
        rand.setAccessible(true);
        id.setAccessible(true);
        // the weapon's own draws are not in the zombie's sequence
        Object[] before = {rand.get(RandStandard.INSTANCE), id.get(RandStandard.INSTANCE)};
        rand.set(RandStandard.INSTANCE, new Random(0));
        var gun = (zombie.inventory.types.HandWeapon) zombie.inventory.InventoryItemFactory.CreateItem(b[2]);
        rand.set(RandStandard.INSTANCE, before[0]);
        id.set(RandStandard.INSTANCE, before[1]);
        ((Shooter) pl).crit = Integer.parseInt(b[3]);
        int part = Integer.parseInt(b[1]);
        var pf = zombie.characters.IsoGameCharacter.class.getDeclaredField("ballisticsController");
        pf.setAccessible(true);
        if (part < 11) {
            java.lang.reflect.Field uf = Class.forName("sun.misc.Unsafe").getDeclaredField("theUnsafe");
            uf.setAccessible(true);
            var c = ((sun.misc.Unsafe) uf.get(null)).allocateInstance(zombie.core.physics.BallisticsController.class);
            float[] record = new float[50];
            record[0] = z.getID();
            record[4] = part;
            for (String s : new String[] {"ballisticsCameraTargets", "cachedBallisticsCameraTargets"}) ZombieProbe.set(c, c.getClass(), s, record);
            for (String s : new String[] {"numberOfCameraTargets", "cachedNumberOfCameraTargets"}) ZombieProbe.set(c, c.getClass(), s, 1);
            pf.set(pl, c);
        }
        if (physics) z.ensureExistsBallisticsTarget(z).add();
        pl.setVariable("ZombieHitReaction", "Shot");
        var to = new zombie.iso.Vector2(z.getX() - pl.getX(), z.getY() - pl.getY());
        to.normalize();
        var fwd = z.getForwardDirection();
        fwd.normalize();
        z.setHitFromBehind(to.dot(fwd) > 0.5F);
        if (z.isCurrentState(zombie.ai.states.ZombieOnGroundState.instance())) z.setReanimateTimer(z.getReanimateTimer() + zombie.core.random.Rand.Next(10));
        if (z.isCurrentState(zombie.ai.states.ZombieGetUpState.instance())) z.setReanimateTimer(zombie.core.random.Rand.Next(60) + 30);
        var cm = zombie.CombatManager.getInstance();
        int hit = cm.processHit(gun, pl, z);
        var m = cm.getClass().getDeclaredMethod("applyRangeHitLocationDamage", zombie.characters.IsoGameCharacter.class, zombie.inventory.types.HandWeapon.class, int.class, float.class);
        m.setAccessible(true);
        if (hit == 2) m.invoke(cm, z, gun, hit, 1.0f);
        z.setHitFromBehind(pl.isBehind(z));
        float damage = z.Hit(gun, pl, Float.parseFloat(b[4]), false, 1.0f, false);
        pf.set(pl, null);
        StringBuilder sb = new StringBuilder("RHIT T " + n + " part=" + hit + " crit=" + pl.isCriticalHit() + " damage=" + damage + " health=" + z.getHealth() + " reaction=" + z.getHitReaction()
            + " behind=" + z.isHitFromBehind() + " physic=" + z.usePhysicHitReaction() + " knockedDown=" + z.isKnockedDown() + " staggerBack=" + z.isStaggerBack() + " crawler=" + z.isBecomeCrawler()
            + " draws=" + id.get(RandStandard.INSTANCE) + " blood");
        for (int i = 0; i < zombie.characterTextures.BloodBodyPartType.MAX.index(); i++) {
            sb.append(' ').append(Math.round(z.getHumanVisual().getBlood(zombie.characterTextures.BloodBodyPartType.FromIndex(i)) * 255.0f));
        }
        out.println(sb);
    }

    static class Shooter extends IsoPlayer {
        int crit;
        Shooter(IsoCell cell, SurvivorDesc desc, int x, int y, int z) { super(cell, desc, x, y, z); }
        @Override public int calculateCritChance(zombie.characters.IsoGameCharacter target) { return crit; }
    }

    /** What CombatManager.processHit leaves on a zombie a bullet hits: the reaction and createCombatData. */
    static void shoot(IsoZombie z, IsoPlayer pl, String[] shot) throws Exception {
        z.setUsePhysicHitReaction(true);
        z.setHitReaction("ShotChest");
        if (shot.length > 3) z.setHealth(Float.parseFloat(shot[3]));
        var target = z.ensureExistsBallisticsTarget(z);
        target.add();
        var data = target.getCombatDamageData();
        data.event = z.getHitReaction();
        data.target = z;
        data.attacker = pl;
        // the weapon's own draws are not in the zombie's sequence
        var rand = RandAbstract.class.getDeclaredField("rand");
        var id = RandAbstract.class.getDeclaredField("id");
        rand.setAccessible(true);
        id.setAccessible(true);
        Object[] before = {rand.get(RandStandard.INSTANCE), id.get(RandStandard.INSTANCE)};
        rand.set(RandStandard.INSTANCE, new Random(0));
        data.handWeapon = (zombie.inventory.types.HandWeapon) zombie.inventory.InventoryItemFactory.CreateItem(shot[2]);
        rand.set(RandStandard.INSTANCE, before[0]);
        id.set(RandStandard.INSTANCE, before[1]);
        data.isoTrap = null;
        data.bodyPart = zombie.core.physics.RagdollBodyPart.values()[Integer.parseInt(shot[1])];
        target.setCombatDamageDataProcessed(false);
    }

    /** The ragdoll's controller and every bone of the zombie, floats as bits. */
    static String ragdollState(IsoZombie z) {
        StringBuilder sb = new StringBuilder("ragdoll=" + z.isRagdoll() + " fall=" + z.isRagdollFall() + " active=" + z.isRagdollSimulationActive()
            + " floor=" + z.isOnFloor() + " front=" + z.isFallOnFront());
        var c = z.getRagdollController();
        if (c != null) {
            sb.append(" upright=").append(c.isUpright()).append(" back=").append(c.isOnBack()).append(" pelvis=").append(c.getPelvisPositionX())
                .append(',').append(c.getPelvisPositionY()).append(',').append(c.getPelvisPositionZ());
        }
        var player = z.getAnimationPlayer();
        var p = new org.lwjgl.util.vector.Vector3f();
        var q = new org.lwjgl.util.vector.Quaternion();
        var s = new org.lwjgl.util.vector.Vector3f();
        int hash = 0;
        StringBuilder bones = new StringBuilder();
        for (int i = 0; i < player.getNumBones(); i++) {
            player.getBoneTransformAt(i).getPRS(p, q, s);
            float[] all = {p.x, p.y, p.z, q.x, q.y, q.z, q.w, s.x, s.y, s.z};
            for (float f : all) hash = hash * 31 + Float.floatToRawIntBits(f);
            if (i < 4) bones.append(" b").append(i).append('=').append(p.x).append(',').append(p.y).append(',').append(p.z).append(',')
                .append(q.x).append(',').append(q.y).append(',').append(q.z).append(',').append(q.w);
        }
        return sb.append(bones).append(" bones=").append(Integer.toHexString(hash)).toString();
    }

    // what a thump can change, put back after the scenario: the object's health, `destroyed`, `open`, `locked` and sprite,
    // and the object lists, sprites, damage and matrices of the affected squares
    static Runnable snapshot(IsoCell cell, IsoObject o, boolean wide) throws Exception {
        boolean isDoor = o instanceof zombie.iso.objects.IsoDoor;
        boolean isWin = o instanceof zombie.iso.objects.IsoWindow;
        Object health = (isDoor || isWin) ? ActionContextProbe.g(o, "health") : null;
        Object destroyed = (isDoor || isWin) ? ActionContextProbe.g(o, "destroyed") : null;
        zombie.iso.sprite.IsoSprite sprite = o.getSprite();
        Object open = (isDoor || isWin) ? ActionContextProbe.g(o, "open") : null;
        Object locked = (isDoor || isWin) ? ActionContextProbe.g(o, "locked") : null;
        Object lockedByKey = isDoor ? ActionContextProbe.g(o, "lockedByKey") : null;
        Object permaLocked = isWin ? ActionContextProbe.g(o, "permaLocked") : null;
        IsoGridSquare a = o.getSquare();
        java.util.List<IsoGridSquare> squares = new java.util.ArrayList<>();
        if (wide) {
            for (int y = a.getY() - 6; y <= a.getY() + 6; y++) {
                for (int x = a.getX() - 6; x <= a.getX() + 6; x++) {
                    IsoGridSquare b = cell.getGridSquare(x, y, a.getZ());
                    if (b != null) squares.add(b);
                }
            }
        } else {
            squares.add(a);
            for (int[] d : new int[][] {{0, -1}, {-1, 0}}) {
                IsoGridSquare b = cell.getGridSquare(a.getX() + d[0], a.getY() + d[1], a.getZ());
                if (b != null) squares.add(b);
            }
        }
        java.util.List<java.util.List<IsoObject>> objects = new java.util.ArrayList<>(), special = new java.util.ArrayList<>();
        java.util.List<java.util.List<zombie.iso.sprite.IsoSprite>> objSprites = new java.util.ArrayList<>();
        java.util.List<java.util.List<Short>> objDamages = new java.util.ArrayList<>();
        for (IsoGridSquare s : squares) {
            java.util.List<IsoObject> objs = copy(s.getObjects());
            objects.add(objs);
            special.add(copy(s.getSpecialObjects()));
            java.util.List<zombie.iso.sprite.IsoSprite> sps = new java.util.ArrayList<>();
            java.util.List<Short> dmgs = new java.util.ArrayList<>();
            for (IsoObject x : objs) {
                sps.add(x.getSprite());
                dmgs.add(x.getDamage());
            }
            objSprites.add(sps);
            objDamages.add(dmgs);
        }
        // the matrices a removed/bent object recalculates
        java.util.List<IsoGridSquare> around = new java.util.ArrayList<>();
        java.util.List<Object[]> matrices = new java.util.ArrayList<>();
        int r = wide ? 4 : 3;
        for (int y = a.getY() - r; y <= a.getY() + r; y++) {
            for (int x = a.getX() - r; x <= a.getX() + r; x++) {
                for (int level = a.getZ() - 1; level <= a.getZ() + 1; level++) {
                    IsoGridSquare s = cell.getGridSquare(x, y, level);
                    if (s == null) continue;
                    around.add(s);
                    matrices.add(new Object[] {ActionContextProbe.g(s, "collideMatrix"), ActionContextProbe.g(s, "pathMatrix"), ActionContextProbe.g(s, "visionMatrix")});
                }
            }
        }
        return () -> {
            try {
                if (health != null) ZombieProbe.set(o, o.getClass(), "health", health);
                if (destroyed != null) ZombieProbe.set(o, o.getClass(), "destroyed", destroyed);
                o.sprite = sprite;
                if (open != null) ZombieProbe.set(o, o.getClass(), "open", open);
                if (locked != null) ZombieProbe.set(o, o.getClass(), "locked", locked);
                if (lockedByKey != null) ZombieProbe.set(o, zombie.iso.objects.IsoDoor.class, "lockedByKey", lockedByKey);
                if (permaLocked != null) ZombieProbe.set(o, zombie.iso.objects.IsoWindow.class, "permaLocked", permaLocked);
                for (int i = 0; i < squares.size(); i++) {
                    IsoGridSquare s = squares.get(i);
                    java.util.List<IsoObject> origObjs = objects.get(i);
                    for (int j = 0; j < origObjs.size(); j++) {
                        origObjs.get(j).sprite = objSprites.get(i).get(j);
                        origObjs.get(j).setDamage(objDamages.get(i).get(j));
                    }
                    boolean changed = wide || !copy(s.getObjects()).equals(origObjs) || !copy(s.getSpecialObjects()).equals(special.get(i));
                    if (changed) {
                        s.getObjects().clear();
                        for (IsoObject x : origObjs) s.getObjects().add(x);
                        s.getSpecialObjects().clear();
                        for (IsoObject x : special.get(i)) s.getSpecialObjects().add(x);
                        s.RecalcProperties();
                    }
                }
                for (int i = 0; i < around.size(); i++) {
                    ZombieProbe.set(around.get(i), IsoGridSquare.class, "collideMatrix", matrices.get(i)[0]);
                    ZombieProbe.set(around.get(i), IsoGridSquare.class, "pathMatrix", matrices.get(i)[1]);
                    ZombieProbe.set(around.get(i), IsoGridSquare.class, "visionMatrix", matrices.get(i)[2]);
                }
            } catch (Exception e) {
                throw new RuntimeException(e);
            }
        };
    }

    // The harness loads no textures, so `IsoWorldInventoryObject.updateSprite` (a broken door's planks and doorknob on
    // the floor, in single-player) would throw on the item's null icon. The items a door or fence drops get an empty `Texture`: its
    // name is null, so the sprite takes the original's fallback texture name.
    static void itemTextures() throws Exception {
        java.lang.reflect.Field uf = Class.forName("sun.misc.Unsafe").getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        sun.misc.Unsafe unsafe = (sun.misc.Unsafe) uf.get(null);
        for (String type : new String[] {"UnusableWood", "MetalBar", "SheetMetal", "MetalPipe", "Wire", "Nails", "Screws", "Plank", "Doorknob", "Hinge", "Sheet", "NutsBolts", "SteelChunk", "SteelPiece"}) {
            zombie.scripting.objects.Item item = zombie.scripting.ScriptManager.instance.getItem("Base." + type);
            if (item != null && item.normalTexture == null) {
                item.normalTexture = (zombie.core.textures.Texture) unsafe.allocateInstance(zombie.core.textures.Texture.class);
            }
        }
    }

    static java.util.List<IsoObject> copy(java.util.List<IsoObject> from) {
        java.util.List<IsoObject> to = new java.util.ArrayList<>();
        for (int i = 0; i < from.size(); i++) to.add(from.get(i));
        return to;
    }

    // the chunks of a 2x2 block that are not loaded yet, as `ActionContextProbe.loadChunks` loads its block, each with the
    // global Rand seeded 12345 (the port loads every chunk so)
    static final java.util.List<Runnable> restoreWeather = new java.util.ArrayList<>();

    /** The weather of a see=1 scenario (temperature 22, no wind, no rain, daylight), or the world's own again. */
    static void weather(boolean set) throws Exception {
        if (!set) {
            for (Runnable r : restoreWeather) r.run();
            restoreWeather.clear();
            return;
        }
        var clim = zombie.iso.weather.ClimateManager.getInstance();
        Object[][] floats = {{zombie.iso.weather.ClimateManager.FLOAT_TEMPERATURE, 22.0f}, {zombie.iso.weather.ClimateManager.FLOAT_PRECIPITATION_INTENSITY, 0.0f},
            {zombie.iso.weather.ClimateManager.FLOAT_HUMIDITY, 0.5f}};
        for (Object[] e : floats) {
            Object c = clim.getClimateFloat((Integer) e[0]);
            float old = (Float) BodyProbe.g(c, "finalValue");
            BodyProbe.setField(c, "finalValue", e[1]);
            restoreWeather.add(() -> { try { BodyProbe.setField(c, "finalValue", old); } catch (Exception x) { throw new RuntimeException(x); } });
        }
        Object[][] fields = {{"windPower", 0.0f}, {"dayLightLagged", 1.0f}, {"nightLagged", 0.0f}};
        for (Object[] e : fields) {
            float old = (Float) BodyProbe.g(clim, (String) e[0]);
            BodyProbe.setField(clim, (String) e[0], e[1]);
            restoreWeather.add(() -> { try { BodyProbe.setField(clim, (String) e[0], old); } catch (Exception x) { throw new RuntimeException(x); } });
        }
    }

    /** The `PL` line: what the zombie eats, then the player's blood, stats, body parts, body and character fields. */
    static String playerState(IsoZombie z, IsoPlayer pl, zombie.iso.objects.IsoDeadBody corpse) throws Exception {
        Object eat = z.eatBodyTarget;
        StringBuilder sb = new StringBuilder("eat=" + (eat == null ? "-" : eat == pl ? "player" : eat == corpse ? "corpse" : "other")
            + " speed=" + BodyProbe.f((Float) ActionContextProbe.g(z, "eatSpeed")) + " bodyToEat=" + (z.bodyToEat == null ? "-" : z.bodyToEat == corpse ? "corpse" : "other")
            + " eating=" + (corpse == null ? pl.getEatingZombies().size() : corpse.getEatingZombies().size()) + " voice=" + ActionContextProbe.g(z, "voiceChoice")
            + " dead=" + (pl.isDead() ? 1 : 0) + " dragDown=" + (pl.isDeathDragDown() ? 1 : 0) + " react=" + pl.getHitReaction() + " blood=");
        for (int i = 0; i < zombie.characterTextures.BloodBodyPartType.MAX.index(); i++) {
            sb.append(' ').append(Math.round(pl.getHumanVisual().getBlood(zombie.characterTextures.BloodBodyPartType.FromIndex(i)) * 255.0f));
        }
        sb.append(" slow=" + BodyProbe.f((Float) ActionContextProbe.g(pl, "slowFactor")) + "," + BodyProbe.f((Float) ActionContextProbe.g(pl, "slowTimer")));
        sb.append(" zblood");
        for (int i = 0; i < zombie.characterTextures.BloodBodyPartType.MAX.index(); i++) {
            sb.append(' ').append(Math.round(z.getHumanVisual().getBlood(zombie.characterTextures.BloodBodyPartType.FromIndex(i)) * 255.0f));
        }
        sb.append(" stats");
        for (zombie.characters.CharacterStat st : zombie.characters.CharacterStat.ORDERED_STATS) sb.append(' ').append(BodyProbe.f(pl.getStats().get(st)));
        sb.append(" parts");
        for (var bp : pl.getBodyDamage().getBodyParts()) {
            sb.append(" | ").append(BodyProbe.f(bp.getPain()));
            for (String fn : BodyProbe.PART_FIELDS) sb.append(' ').append(BodyProbe.fv(bp, fn));
        }
        sb.append(" bodyst");
        for (String fn : BodyProbe.BODY_FIELDS) sb.append(' ').append(BodyProbe.fv(pl.getBodyDamage(), fn));
        sb.append(" |");
        for (String fn : BodyProbe.CHAR_FIELDS) sb.append(' ').append(BodyProbe.fv(pl, fn));
        return sb.toString();
    }

    /** Every square of the 2x2 chunk block: whether the first player could see it. */
    static void couldSee(IsoCell cell, int blockX, int blockY, boolean value) {
        for (int x = blockX * 8; x < blockX * 8 + 16; x++) {
            for (int y = blockY * 8; y < blockY * 8 + 16; y++) {
                for (int z = 0; z < 8; z++) {
                    IsoGridSquare s = cell.getGridSquare(x, y, z);
                    if (s != null) s.setCouldSee(0, value);
                }
            }
        }
    }

    static void loadBlock(IsoCell cell, int blockX, int blockY) throws Exception {
        java.lang.reflect.Method gp = IsoChunk.class.getDeclaredMethod("getFromPool");
        gp.setAccessible(true);
        ServerMap sm = ServerMap.instance;
        ServerMap.ServerCell[] cellMap = (ServerMap.ServerCell[]) ActionContextProbe.g(sm, "cellMap");
        int width = (Integer) ActionContextProbe.g(sm, "width");
        for (int wx = blockX; wx <= blockX + 1; wx++) {
            for (int wy = blockY; wy <= blockY + 1; wy++) {
                int cx = wx / 8, cy = wy / 8;
                ServerMap.ServerCell sc = null;
                for (Object o : sm.loadedCells) {
                    if (((ServerMap.ServerCell) o).wx == cx && ((ServerMap.ServerCell) o).wy == cy) sc = (ServerMap.ServerCell) o;
                }
                if (sc == null) {
                    sc = new ServerMap.ServerCell();
                    sc.wx = cx;
                    sc.wy = cy;
                    cellMap[(cy - sm.getMinY()) * width + (cx - sm.getMinX())] = sc;
                    sm.loadedCells.add(sc);
                    sc.isLoaded = true;
                }
                if (sc.chunks[wx - cx * 8][wy - cy * 8] != null) continue;
                java.lang.reflect.Field rf = RandAbstract.class.getDeclaredField("rand");
                rf.setAccessible(true);
                rf.set(RandStandard.INSTANCE, new Random(12345));
                IsoChunk ch = (IsoChunk) gp.invoke(null);
                ch.wx = wx;
                ch.wy = wy;
                zombie.iso.CellLoader.LoadCellBinaryChunk(cell, wx, wy, ch);
                ch.loadInWorldStreamerThread();
                sc.chunks[wx - cx * 8][wy - cy * 8] = ch;
                ch.loaded = true;
            }
        }
    }

    static String barricadeState(zombie.iso.objects.IsoBarricade b, boolean showMetal) throws Exception {
        int[] h = (int[]) ActionContextProbe.g(b, "plankHealth");
        String s = " barricade=" + h[0] + "," + h[1] + "," + h[2] + "," + h[3] + " bsprite=" + (b.getSprite() == null || b.getSprite().getName() == null ? "-" : b.getSprite().getName())
            + " bsquare=" + b.getSquare().getX() + "," + b.getSquare().getY() + " bindex=" + b.getObjectIndex();
        if (showMetal) {
            s += " bmetal=" + ActionContextProbe.g(b, "metalHealth") + "," + ActionContextProbe.g(b, "metalBarHealth");
        }
        return s;
    }

    static String objectState(IsoZombie z, IsoObject o) throws Exception {
        StringBuilder sb = new StringBuilder();
        if (o instanceof zombie.iso.objects.IsoDoor d) {
            sb.append("health=").append(d.getHealth()).append(" destroyed=").append(d.isDestroyed()).append(" open=").append(d.IsOpen());
        } else if (o instanceof zombie.iso.objects.IsoWindow w) {
            sb.append("health=").append(w.getHealth()).append(" destroyed=").append(w.isDestroyed()).append(" open=").append(w.IsOpen())
                .append(" sprite=").append(w.getSprite() == null ? "-" : w.getSprite().getName())
                .append(" canClimb=").append(w.canClimbThrough(z));
        } else {
            sb.append("damage=").append(o.getDamage())
                .append(" sprite=").append(o.getSprite() == null || o.getSprite().getName() == null ? "-" : o.getSprite().getName());
        }
        sb.append(" index=").append(o.getObjectIndex()).append(" surrounding=").append(z.getSurroundingThumpers());
        sb.append(" thumpTarget=").append(z.getThumpTarget() == null ? "-" : z.getThumpTarget().getClass().getSimpleName())
            .append(" thumpTimer=").append(z.getThumpTimer()).append(" timeThumping=").append(z.getTimeThumping())
            .append(" thumpFlag=").append(ActionContextProbe.g(z, "thumpFlag")).append(" thumpCondition=").append(ActionContextProbe.g(z, "thumpCondition"));
        return sb.toString();
    }

    // the `IsoDeadBody` objects on the squares around the zombie's (8280, 11670, 0), as far as a bomb throws it
    static java.util.List<zombie.iso.objects.IsoDeadBody> corpses(IsoCell cell) {
        java.util.List<zombie.iso.objects.IsoDeadBody> list = new java.util.ArrayList<>();
        for (int cx = 8268; cx <= 8292; cx++) {
            for (int cy = 11658; cy <= 11682; cy++) {
                IsoGridSquare s = cell.getGridSquare(cx, cy, 0);
                if (s == null) continue;
                for (int i = 0; i < s.getStaticMovingObjects().size(); i++) {
                    if (s.getStaticMovingObjects().get(i) instanceof zombie.iso.objects.IsoDeadBody b) list.add(b);
                }
            }
        }
        return list;
    }

    // `CORPSE T <tick> ...`: what `IsoDeadBody(died)` copied from the zombie
    static String corpseLine(int tick, zombie.iso.objects.IsoDeadBody b) throws Exception {
        zombie.iso.Vector2 fd = (zombie.iso.Vector2) ActionContextProbe.g(b, "forwardDirection");
        return "CORPSE T " + tick + " x=" + b.getX() + " y=" + b.getY() + " z=" + b.getZ()
            + " sq=" + b.getSquare().getX() + "," + b.getSquare().getY() + "," + b.getSquare().getZ()
            + " angle=" + ActionContextProbe.g(b, "angle") + " fwd=" + fd.x + "," + fd.y
            + " fallOnFront=" + b.isFallOnFront() + " killedByFall=" + b.isKilledByFall() + " crawling=" + b.isCrawling()
            + " ragdollFall=" + ActionContextProbe.g(b, "ragdollFall") + " female=" + b.isFemale()
            + " wasZombie=" + ActionContextProbe.g(b, "wasZombie") + " fakeDead=" + b.isFakeDead() + " skeleton=" + b.isSkeleton()
            + " rotStage=" + ActionContextProbe.g(b, "zombieRotStageAtDeath")
            + " items=" + b.getContainer().getItems().size() + " worn=" + b.getWornItems().size() + " attached=" + b.getAttachedItems().size()
            + " collidable=" + ActionContextProbe.g(b, "collidable") + " solid=" + ActionContextProbe.g(b, "solid");
    }

    // `zsq`: the collide, path and vision matrices the harness's chunk loading left on every square of the four loaded chunks
    // (`loadInWorldStreamerThread`'s own pass sees only the squares of its chunk, so the bits across a chunk border stay as
    // the square was made: blocked for movement), which `IsoGridSquare.testCollideAdjacent` reads
    static void squareMatrices(PrintStream out, IsoCell cell) throws Exception {
        if (!ActionContextProbe.chunksLoaded) {
            ActionContextProbe.loadChunks(cell);
            ActionContextProbe.chunksLoaded = true;
            ServerLOS.init();
        }
        out.println("SCENARIO zsq");
        for (int wx = 1034; wx <= 1035; wx++) {
            for (int wy = 1458; wy <= 1459; wy++) {
                IsoChunk ch = null;
                for (Object o : ServerMap.instance.loadedCells) {
                    ServerMap.ServerCell sc = (ServerMap.ServerCell) o;
                    int cx = wx - sc.wx * 8, cy = wy - sc.wy * 8;
                    if (cx >= 0 && cx < 8 && cy >= 0 && cy < 8 && sc.chunks[cx][cy] != null) ch = sc.chunks[cx][cy];
                }
                out.println("CHUNK " + wx + " " + wy + " levels=" + ch.getMinLevel() + ".." + ch.getMaxLevel());
                for (int z = ch.getMinLevel(); z <= ch.getMaxLevel(); z++) {
                    for (int y = 0; y < 8; y++) {
                        for (int x = 0; x < 8; x++) {
                            IsoGridSquare sq = ch.getGridSquare(x, y, z);
                            if (sq == null) continue;
                            out.println("SQ " + sq.getX() + "," + sq.getY() + "," + sq.getZ()
                                + " c=" + Integer.toHexString((Integer) ActionContextProbe.g(sq, "collideMatrix"))
                                + " p=" + Integer.toHexString((Integer) ActionContextProbe.g(sq, "pathMatrix"))
                                + " v=" + Integer.toHexString((Integer) ActionContextProbe.g(sq, "visionMatrix")));
                        }
                    }
                }
            }
        }
        out.println("END zsq");
    }

    public static void main(String[] a) throws Exception {
        java.util.TimeZone.setDefault(java.util.TimeZone.getTimeZone("UTC"));
        ServerHarness.run(a[0], out -> {
            for (int i = 1; i < a.length; i++) {
                if (a[i].equals("zsq")) squareMatrices(out, zombie.iso.IsoWorld.instance.currentCell);
                else if (a[i].startsWith("zai:")) scenario(out, a[i], zombie.iso.IsoWorld.instance.currentCell);
                else throw new IllegalArgumentException("unknown scenario " + a[i]);
            }
        });
    }
}
