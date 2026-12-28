import java.io.PrintStream;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.HexFormat;
import se.krka.kahlua.luaj.compiler.LuaCompiler;
import zombie.Lua.LuaManager;
import zombie.SandboxOptions;
import zombie.VirtualZombieManager;
import zombie.ZomboidFileSystem;
import zombie.characters.IsoZombie;
import zombie.characters.SurvivorDesc;
import zombie.characters.animals.AnimalDefinitions;
import zombie.characters.animals.AnimalGenomeDefinitions;
import zombie.characters.animals.datas.AnimalBreed;
import zombie.characters.animals.datas.AnimalGrowStage;
import zombie.core.random.RandStandard;
import zombie.core.skinnedmodel.ModelManager;
import zombie.core.skinnedmodel.animation.debug.AnimationPlayerRecorder;
import zombie.core.skinnedmodel.model.Model;
import zombie.core.skinnedmodel.population.OutfitRNG;
import zombie.entity.GameEntityManager;

/**
 * loaddefs: AnimalDefinitions.getAnimalDefs with the game's Lua (every field of every definition, breed, sound, stage and
 * gene), the script args[2] over their Lua API, VirtualZombieManager.init for each of a few sandbox settings,
 * GameEntityManager.Init and Save over the files args[3], and AnimationPlayerRecorder.initMessaging.
 */
public final class LoadDefsProbe {
    static final String[] DEFINITION = {
        "animalTypeStr", "bodyModelStr", "bodyModelSkelNoHeadStr", "bodyModelFleeceStr", "bodyModelSkelStr",
        "bodyModelHeadlessStr", "textureSkeleton", "textureSkeletonBloody", "textureRotten", "textureSkinned",
        "animset", "mate", "shadoww", "shadowfm", "shadowbm", "turnDelta", "animalSize", "minSize", "maxSize",
        "minAge", "minEnclosureSize", "babyType", "minAgeForBaby", "maxAgeGeriatric", "udder", "female", "male",
        "alwaysFleeHumans", "fleeZombies", "canBeAttached", "canBeTransported", "hungerMultiplier",
        "thirstMultiplier", "healthLossMultiplier", "wanderMul", "idleTypeNbr", "eatingTypeNbr", "sittingTypeNbr",
        "eatFromMother", "periodicRun", "pregnantPeriod", "eatGrass", "sitRandomly", "eatTypeTrough", "canBeMilked",
        "minBaby", "maxBaby", "idleEmoteChance", "eggsPerDay", "eggType", "fertilizedTimeMax", "timeToHatch",
        "canBePicked", "hutches", "enterHutchTime", "exitHutchTime", "genes", "minMilk", "maxMilk", "maxWool",
        "minWeight", "maxWeight", "carcassItem", "attackDist", "attackTimer", "dontAttackOtherMale",
        "canBeFeedByHand", "baseDmg", "milkAnimPreset", "feedByHandType", "trailerBaseSize", "canBePet", "attackBack",
        "collisionSize", "baseEncumbrance", "matingPeriodStart", "matingPeriodEnd", "timeBeforeNextPregnancy",
        "thirstHungerTrigger", "collidable", "canThump", "wild", "spottingDist", "group", "canBeAlerted", "dung",
        "attackIfStressed", "happyAnim", "ropeBone", "minClutchSize", "maxClutchSize", "layEggPeriodStart",
        "stressAboveGround", "canClimbStairs", "stressUnderRain", "canClimbFences", "needMom", "canBeDomesticated",
        "dungChancePerDay", "hungerBoost", "thirstBoost", "distToEat", "knockdownAttack", "minBodyPart",
        "canDoLaceration", "maxBlood", "minBlood", "litterEatTogether", "addTrackingXp", "corpseSize", "corpseLength",
        "idleSoundRadius", "idleSoundVolume", "wildFleeTimeUntilDeadTimer", "canBeKilledWithoutWeapon",
        "feedByHandAnim",
    };
    static final String[] BREED = {
        "name", "texture", "textureMale", "textureBaby", "minWeightBonus", "maxWeightBonus", "milkType", "woolType",
        "invIconMale", "invIconFemale", "invIconBaby", "invIconMaleDead", "invIconFemaleDead", "invIconBabyDead",
        "invIconMaleSkel", "invIconFemaleSkel", "invIconBabySkel", "leather", "headItem", "featherItem", "maxFeather",
        "rottenTexture",
    };
    static final StringBuilder out = new StringBuilder("== defs\n");

    public static void main(String[] args) {
        try {
            run(args);
        } catch (Throwable failure) {
            failure.printStackTrace(System.err);
            System.exit(1);
        }
    }

    static Object get(Object o, String name) throws Exception {
        Field f = o.getClass().getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o);
    }

    static void fields(Object o, String... names) throws Exception {
        for (String n : names) out.append(' ').append(n).append('=').append(get(o, n)).append('\n');
    }

    static void systems(String label, Object manager, String list) throws Exception {
        out.append(label);
        for (Object s : (Iterable<?>) get(manager, list)) out.append(' ').append(s.getClass().getSimpleName());
        out.append('\n');
    }

    /** GameEntityManager.Init over each `version file-as-hex` line, then what Save writes. */
    static void entities(Path fixtures) throws Exception {
        Path file = ZomboidFileSystem.instance.getFileInCurrentSave("entity_data.bin").toPath();
        for (String line : Files.readAllLines(fixtures)) {
            String[] f = line.split(" ");
            Files.deleteIfExists(file);
            if (!f[1].equals("none")) Files.write(file, f[1].equals("empty") ? new byte[0] : HexFormat.of().parseHex(f[1]));
            GameEntityManager.Reset();
            GameEntityManager.Init(Integer.parseInt(f[0]));
            Field engine = GameEntityManager.class.getDeclaredField("engine");
            engine.setAccessible(true);
            Object manager = get(engine.get(null), "systemManager");
            systems("SYSTEMS", manager, "systems");
            systems("UPDATERS", manager, "updaterSystems");
            systems("SIMULATION", manager, "simulationUpdaterSystems");
            systems("RENDERERS", manager, "rendererSystems");
            GameEntityManager.Save();
            out.append("SAVED ").append(HexFormat.of().formatHex(Files.readAllBytes(file))).append('\n');
        }
        GameEntityManager.Reset();
    }

    /** AnimationPlayerRecorder.initMessaging, then its watcher told about each version of the trigger file. */
    static void recorder() throws Exception {
        AnimationPlayerRecorder.initMessaging();
        AnimationPlayerRecorder.initMessaging();
        Field watcher = AnimationPlayerRecorder.class.getDeclaredField("setAnimationRecordingTriggerWatcher");
        watcher.setAccessible(true);
        String path = ZomboidFileSystem.instance.getMessagingDirSub("Trigger_AnimationRecorder.xml");
        String open = "<triggerSetAnimationRecorderFile>";
        String close = "</triggerSetAnimationRecorderFile>";
        for (String text : new String[] {
            open + "<isRecording>true</isRecording><selectedTabId>tab 1</selectedTabId>" + close,
            open + "<isRecording>false</isRecording><discard> 1 </discard>" + close,
            open + "<isRecording>maybe</isRecording><selectedTabId/>" + close,
            "<other><isRecording>true</isRecording></other>",
            "<broken",
            open + close}) {
            Files.writeString(Path.of(path), text);
            ((zombie.PredicatedFileWatcher) watcher.get(null)).onModified(path);
            out.append("RECORDER");
            for (String n : new String[] {"animationRecorderActiveAll", "animationRecorderDiscard", "selectedTabId"}) {
                Field f = AnimationPlayerRecorder.class.getDeclaredField(n);
                f.setAccessible(true);
                out.append(" [").append(f.get(null)).append(']');
            }
            out.append('\n');
        }
    }

    static void run(String[] args) throws Exception {
        PrintStream result = System.out;
        System.setOut(System.err);
        ForageInitProbe.setup(args);
        // the models need a window: any name is a loaded one
        Field unsafe = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        unsafe.setAccessible(true);
        Model model = (Model) ((sun.misc.Unsafe) unsafe.get(null)).allocateInstance(Model.class);
        Field models = ModelManager.class.getDeclaredField("modelMap");
        models.setAccessible(true);
        models.set(ModelManager.instance, new HashMap<String, Model>() {
            @Override
            public Model get(Object key) {
                return model;
            }
        });
        AnimalDefinitions.Reset();
        for (AnimalDefinitions d : AnimalDefinitions.getAnimalDefs().values()) {
            out.append("DEFINITION\n");
            fields(d, DEFINITION);
            for (AnimalGrowStage s : d.stages)
                out.append("STAGE ").append(s.stage).append(' ').append(s.ageToGrow).append(' ').append(s.nextStage).append(' ')
                    .append(s.nextStageMale).append('\n');
            for (AnimalBreed b : d.breeds) {
                out.append("BREED\n");
                fields(b, BREED);
                if (b.forcedGenes != null)
                    for (var g : b.forcedGenes.values())
                        out.append("GENE ").append(g.name).append(' ').append(g.minValue).append(' ').append(g.maxValue).append('\n');
                for (Object s : ((HashMap<?, ?>) get(b, "sounds")).values()) {
                    out.append("SOUND\n");
                    fields(s, "id", "soundName", "intervalMin", "intervalMax", "slot", "priority");
                    out.append(" valid=").append(((AnimalBreed.Sound) s).isIntervalValid()).append('\n');
                }
            }
        }
        for (AnimalGenomeDefinitions g : AnimalGenomeDefinitions.fullGenomeDef.values()) {
            out.append("GENOME\n");
            fields(g, "name", "currentValue", "minValue", "maxValue", "forcedValues");
            if (g.ratios != null)
                for (var r : g.ratios.entrySet()) out.append("RATIO ").append(r.getKey()).append(' ').append(r.getValue()).append('\n');
        }
        out.append("DISORDERS ").append(AnimalGenomeDefinitions.geneticDisorder).append('\n');

        LuaManager.env.rawset("emit", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
            out.append(frame.get(0)).append('\n');
            return 0;
        });
        ForageInitProbe.seed(RandStandard.INSTANCE, 3);
        Object[] r = LuaManager.caller.pcall(LuaManager.thread,
            LuaCompiler.loadstring(Files.readString(Path.of(args[2])), "loaddefs", LuaManager.env));
        if (r[0] != Boolean.TRUE) out.append("ERROR ").append(r[1]).append('\n');

        PrintStream zombies = new PrintStream(new java.io.OutputStream() {
            @Override
            public void write(int c) {
                if (c != '\r') out.append((char) c);
            }
        });
        int[][] settings = {{4, 4, 4, 1}, {1, 1, 1, 2}, {2, 2, 2, 3}, {3, 3, 6, 1}};
        for (int i = 0; i < settings.length; i++) {
            int[] s = settings[i];
            out.append("ZOMBIES ").append(i).append('\n');
            SandboxOptions o = SandboxOptions.instance;
            o.lore.speed.setValue(s[0]);
            o.lore.strength.setValue(s[1]);
            o.lore.memory.setValue(s[2]);
            o.lore.activeOnly.setValue(s[3]);
            ForageInitProbe.seed(RandStandard.INSTANCE, 20 + i);
            OutfitRNG.setSeed(30 + i);
            Field ids = SurvivorDesc.class.getDeclaredField("idCount");
            ids.setAccessible(true);
            ids.setInt(null, 100);
            VirtualZombieManager.instance.Reset();
            VirtualZombieManager.instance.init();
            for (Object z : (Iterable<?>) get(VirtualZombieManager.instance, "reusableZombies"))
                ZombieProbe.dump(zombies, (IsoZombie) z, ((IsoZombie) z).getDescriptor(), 0);
            zombies.flush();
            out.append("next ").append(RandStandard.INSTANCE.Next(1000000)).append('\n');
        }
        entities(Path.of(args[3]));
        recorder();
        result.write(out.toString().getBytes(java.nio.charset.StandardCharsets.UTF_8));
        result.flush();
        Runtime.getRuntime().halt(0);
    }
}
