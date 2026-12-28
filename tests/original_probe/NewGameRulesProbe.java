import java.io.PrintStream;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import se.krka.kahlua.luaj.compiler.LuaCompiler;
import zombie.GameTime;
import zombie.Lua.LuaManager;
import zombie.SandboxOptions;
import zombie.characters.HaloTextHelper;
import zombie.characters.IsoGameCharacter;
import zombie.characters.IsoPlayer;
import zombie.characters.BodyDamage.Fitness;
import zombie.characters.professions.CharacterProfessionDefinition;
import zombie.characters.skills.PerkFactory;
import zombie.characters.traits.CharacterTraitDefinition;
import zombie.characters.traits.CharacterTraits;
import zombie.config.ConfigOption;
import zombie.core.Core;
import zombie.core.random.RandStandard;
import zombie.inventory.ItemConfigurator;
import zombie.iso.IsoWorld;
import zombie.scripting.ScriptManager;
import zombie.scripting.objects.CharacterProfession;
import zombie.scripting.objects.CharacterTrait;
import zombie.scripting.objects.Registries;

/**
 * newgamerules: the rules of a new game, on ForageInitProbe's world. The player is the save's, with its perks, XP, traits,
 * recipes, boosts and exercises emptied before each character. What a HashMap keyed by PerkFactory.Perk orders (an
 * identity hash) is printed sorted.
 */
public final class NewGameRulesProbe {
    static final StringBuilder out = new StringBuilder();

    static Object get(Class<?> c, Object o, String name) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o);
    }

    static void lua(String chunk) throws Exception {
        Object[] r = LuaManager.caller.pcall(LuaManager.thread, LuaCompiler.loadstring(chunk, "chunk", LuaManager.env));
        if (r[0] != Boolean.TRUE) out.append("ERROR ").append(r[1]).append('\n');
    }

    static void time(String tag) throws Exception {
        var g = GameTime.instance;
        out.append(tag).append(' ').append(g.getStartYear()).append(' ').append(g.getStartMonth()).append(' ').append(g.getStartDay())
            .append(' ').append(g.getStartTimeOfDay()).append(' ').append(g.getMinutesPerDay())
            .append(' ').append(get(GameTime.class, g, "multiplierBias"));
    }

    static void sandbox(String chunk) throws Exception {
        lua(chunk);
        SandboxOptions.instance.updateFromLua();
        time("TIME");
        ForageInitProbe.seed(RandStandard.INSTANCE, 3);
        var g = GameTime.instance;
        g.init();
        for (String f : new String[] {"day", "month", "year", "timeOfDay", "helicopterDay1", "helicopterTime1Start", "helicopterTime1End",
            "minutesStamp"})
            out.append(' ').append(get(GameTime.class, g, f));
        out.append('\n');
    }

    static void options() throws Exception {
        for (Object o : (List<?>) get(SandboxOptions.class, SandboxOptions.instance, "options")) {
            ConfigOption c = ((SandboxOptions.SandboxOption) o).asConfigOption();
            out.append("OPTION ").append(c.getName()).append(' ').append(c.getValueAsString()).append('\n');
        }
    }

    static void ids(String tag, String field) throws Exception {
        var names = new TreeMap<Integer, List<String>>();
        for (var e : ((Map<?, ?>) get(ItemConfigurator.class, null, field)).entrySet())
            names.computeIfAbsent(((ItemConfigurator.IntegerStore) e.getValue()).get(), k -> new ArrayList<>()).add((String) e.getKey());
        for (var e : names.entrySet()) {
            e.getValue().sort(null);
            for (String name : e.getValue()) out.append(tag).append(' ').append(e.getKey()).append(' ').append(name).append('\n');
        }
    }

    static void character(IsoPlayer p, CharacterProfession profession, List<CharacterTrait> traits, double hours) throws Exception {
        ((List<?>) get(IsoGameCharacter.class, p, "perkList")).clear();
        p.getXp().xpMap.clear();
        ((Map<CharacterTrait, Boolean>) get(CharacterTraits.class, p.getCharacterTraits(), "traits")).replaceAll((t, v) -> false);
        ((List<?>) get(CharacterTraits.class, p.getCharacterTraits(), "knownTraits")).clear();
        p.getKnownRecipes().clear();
        ((Map<?, ?>) get(Fitness.class, p.getFitness(), "exercises")).clear();
        ((Map<?, ?>) get(Fitness.class, p.getFitness(), "regularityMap")).clear();
        p.getNutrition().setWeight(80.0);
        p.setHoursSurvived(hours);
        ((String[]) get(HaloTextHelper.class, null, "queuedLines"))[0] = null;
        ((String[]) get(HaloTextHelper.class, null, "currentLines"))[0] = null;
        var definition = CharacterProfessionDefinition.getCharacterProfessionDefinition(profession);
        p.getDescriptor().setCharacterProfession(profession);
        p.getDescriptor().setProfessionSkills(definition);
        out.append("== ").append(Registries.CHARACTER_PROFESSION.getLocation(profession));
        for (var t : traits) out.append(' ').append(Registries.CHARACTER_TRAIT.getLocation(t));
        out.append(' ').append(hours).append('\n');

        // IsoWorld.init
        p.applyTraits(traits);
        if (definition.hasGrantedRecipes()) p.getKnownRecipes().addAll(definition.getGrantedRecipes());
        for (var t : traits) {
            if (t == null) continue;
            var d = CharacterTraitDefinition.getCharacterTraitDefinition(t);
            p.getKnownRecipes().addAll(d.getGrantedRecipes());
        }
        var granted = new ArrayList<>(p.getKnownRecipes());
        ForageInitProbe.seed(RandStandard.INSTANCE, 4);
        p.getFitness().init();
        out.append("rand ").append(zombie.core.random.Rand.Next(1000000)).append('\n');
        ScriptManager.instance.checkAutoLearn(p);
        ScriptManager.instance.checkMetaRecipes(p);

        for (var perk : PerkFactory.PerkList)
            if (p.getPerkLevel(perk) != 0 || p.getXp().xpMap.containsKey(perk) || p.getDescriptor().getXPBoostMap().containsKey(perk))
                out.append(perk.getId()).append(' ').append(p.getPerkLevel(perk)).append(' ').append(p.getXp().xpMap.get(perk))
                    .append(' ').append(p.getDescriptor().getXPBoostMap().get(perk)).append('\n');
        var known = new ArrayList<String>();
        for (var t : p.getCharacterTraits().getKnownTraits()) known.add(Registries.CHARACTER_TRAIT.getLocation(t).toString());
        known.sort(null);
        out.append("traits ").append(known).append('\n');
        granted.sort(null);
        out.append("granted ").append(granted).append('\n');
        var recipes = new ArrayList<>(p.getKnownRecipes());
        recipes.sort(null);
        out.append("recipes ").append(recipes).append('\n');
        out.append("weight ").append(p.getNutrition().getWeight()).append('\n');
        out.append("regularity ").append(new TreeMap<>((Map<String, Float>) get(Fitness.class, p.getFitness(), "regularityMap"))).append('\n');
        halo();
    }

    static void halo() throws Exception {
        String queued = ((String[]) get(HaloTextHelper.class, null, "queuedLines"))[0];
        var lines = new ArrayList<>(List.of(String.valueOf(queued).split("\\[br/\\]")));
        lines.sort(null);
        out.append("halo ").append(lines).append('\n');
    }

    public static void main(String[] args) {
        try {
            run(args);
        } catch (Throwable failure) {
            failure.printStackTrace(System.err);
            Runtime.getRuntime().halt(1);
        }
    }

    static void run(String[] args) throws Exception {
        PrintStream result = System.out;
        System.setOut(System.err);
        IsoPlayer p = ForageInitProbe.setup(args);
        LuaManager.env.rawset("emit", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
            out.append(frame.get(0)).append('\n');
            return 0;
        });
        out.append("== rules\n");
        Field nextId = ItemConfigurator.class.getDeclaredField("nextId");
        nextId.setAccessible(true);
        nextId.setInt(null, 0);
        IsoWorld.instance.metaGrid.zones.clear();
        ItemConfigurator.Preprocess();
        ids("STRING", "STRING_INTEGER_HASH_MAP");
        ids("TILE", "TILE_INTEGER_HASH_MAP");

        for (int i = 0; i < 16; i++) {
            ForageInitProbe.seed(RandStandard.INSTANCE, i);
            Core.getInstance().initPoisonousBerry();
            Core.getInstance().initPoisonousMushroom();
            out.append("POISON ").append(Core.getInstance().getPoisonousBerry()).append(' ').append(Core.getInstance().getPoisonousMushroom())
                .append('\n');
        }

        sandbox("");
        options();
        for (int i = 1; i <= 9; i++) sandbox("SandboxVars.StartTime = " + i);
        for (int i = 1; i <= 30; i++) sandbox("SandboxVars.DayLength = " + i);
        for (int i = 1; i <= 12; i++) sandbox("SandboxVars.StartMonth = " + i + " SandboxVars.StartDay = " + (i * 2) + " SandboxVars.StartYear = " + i);
        for (int i = 1; i <= 4; i++) sandbox("SandboxVars.Helicopter = " + i);
        sandbox("SandboxVars.Zombies = 2 SandboxVars.ZombieLore.Speed = 3 SandboxVars.FoodLootNew = 0.05 SandboxVars.StarterKit = true "
            + "SandboxVars.Map.AllowMiniMap = true SandboxVars.ZombieConfig.PopulationMultiplier = 2.5 SandboxVars.LockedHouses = 99");
        options();

        var unemployed = CharacterProfession.UNEMPLOYED;
        for (var profession : CharacterProfessionDefinition.characterProfessionDefinitions.keySet())
            character(p, profession, List.of(), 0.0);
        for (var trait : CharacterTraitDefinition.characterTraitDefinitions.keySet()) character(p, unemployed, List.of(trait), 0.0);
        character(p, CharacterProfession.LUMBERJACK, List.of(CharacterTrait.STRONG, CharacterTrait.ATHLETIC, CharacterTrait.INVENTIVE), 5.0);
        character(p, CharacterProfession.FIRE_OFFICER, List.of(CharacterTrait.HERBALIST, CharacterTrait.OBESE, CharacterTrait.EMACIATED), 5.0);

        // in a house, for the key ring
        var room = IsoWorld.instance.metaGrid.buildings.get(100).rooms.get(0);
        p.setX(room.getRects().get(0).x + 0.5F);
        p.setY(room.getRects().get(0).y + 0.5F);
        p.setZ(room.level);
        out.append("AT ").append(p.getX()).append(' ').append(p.getY()).append(' ').append(p.getZ()).append(' ').append(room.getName()).append('\n');
        ForageInitProbe.seed(RandStandard.INSTANCE, 5);
        lua(Files.readString(Path.of(args[2])));
        halo();
        result.print(out);
        result.flush();
        Runtime.getRuntime().halt(0);
    }
}
