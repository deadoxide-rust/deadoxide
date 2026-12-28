import java.io.DataOutputStream;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.nio.file.Files;
import java.nio.ByteBuffer;
import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import zombie.GameWindow;
import zombie.ZomboidFileSystem;
import zombie.core.Core;
import zombie.world.WorldDictionary;
import zombie.savefile.PlayerDB;
import zombie.network.id.ObjectIDManager;
import zombie.iso.IsoMetaGrid;
import zombie.iso.IsoMetaCell;
import zombie.iso.LotHeader;
import zombie.iso.RoomDef;
import zombie.iso.BuildingDef;
import zombie.GameTime;
import zombie.iso.weather.ClimateManager;
import zombie.characters.BodyDamage.Nutrition;
import zombie.characters.BodyDamage.Fitness;
import zombie.characters.Stats;
import zombie.characters.CharacterStat;
import zombie.characters.traits.CharacterTraits;
import zombie.scripting.objects.CharacterTrait;
import zombie.characters.IsoPlayer;
import zombie.inventory.types.ComboItem;
import zombie.inventory.types.Clothing;
import zombie.iso.IsoCell;

/** The map_ver.bin part of a new game's original GameWindow.save(boolean), in an isolated scratch save. */
public class NewGameSaveProbe extends SaveProbeBase {
    static void dictionary(File dir, String label, File source, java.io.PrintStream out) throws Exception {
        Class<?> dc = Class.forName("zombie.world.DictionaryData");
        Constructor<?> ctor = dc.getDeclaredConstructor();
        ctor.setAccessible(true);
        Object d = ctor.newInstance();
        Method reset = dc.getDeclaredMethod("reset");
        reset.setAccessible(true);
        reset.invoke(d);
        for (String c : new String[]{"zombie.world.StringDictionary", "zombie.world.ScriptsDictionary"}) {
            Method m = Class.forName(c).getDeclaredMethod("reset");
            m.setAccessible(true);
            m.invoke(null);
        }
        if (source != null) {
            Method load = dc.getDeclaredMethod("loadFromByteBuffer", ByteBuffer.class);
            load.setAccessible(true);
            load.invoke(d, ByteBuffer.wrap(Files.readAllBytes(source.toPath())));
        }
        ByteBuffer bb = ByteBuffer.allocate(5242880);
        Method save = dc.getDeclaredMethod("saveToByteBuffer", ByteBuffer.class);
        save.setAccessible(true);
        save.invoke(d, bb);
        File file = new File(dir, label + "/WorldDictionary.bin");
        file.getParentFile().mkdirs();
        byte[] bytes = java.util.Arrays.copyOf(bb.array(), bb.position());
        Files.write(file.toPath(), bytes);
        out.println("dictionary " + label + " " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
    }

    static void dictionaryItems(java.io.PrintStream out) throws Exception {
        game = NewGameSaveProbe.class.getClassLoader();
        // 42.23: RandStandard builds its generator in its constructor (no init())
        Class<?> dc = Class.forName("zombie.world.DictionaryData");
        Constructor<?> ctor = dc.getDeclaredConstructor();
        ctor.setAccessible(true);
        Object data = ctor.newInstance();
        Method reset = dc.getDeclaredMethod("reset");
        reset.setAccessible(true);
        reset.invoke(data);
        for (String c : new String[]{"zombie.world.StringDictionary", "zombie.world.ScriptsDictionary"}) {
            Method m = Class.forName(c).getDeclaredMethod("reset");
            m.setAccessible(true);
            m.invoke(null);
        }
        Class<?> infoClass = Class.forName("zombie.world.ItemInfo");
        Constructor<?> infoCtor = infoClass.getDeclaredConstructor();
        infoCtor.setAccessible(true);
        java.util.Map<String,Object> list = new java.util.HashMap<>();
        for (String[] entry : new String[][]{
            {"Base.Bag", "pz-vanilla", "false"},
            {"Base.Apple", "pz-vanilla", "false"},
            {"Other.Shoes", "custom-mod", "false"},
            {"Base.Obsolete", "pz-vanilla", "true"},
            {"Base.Bag2", "pz-vanilla", "false"},
        }) {
            Object info = infoCtor.newInstance();
            set(info, "zombie.world.DictionaryInfo", "fullType", entry[0]);
            set(info, "zombie.world.DictionaryInfo", "moduleName", entry[0].split("\\.")[0]);
            set(info, "zombie.world.DictionaryInfo", "name", entry[0].split("\\.")[1]);
            set(info, "zombie.world.DictionaryInfo", "modId", entry[1]);
            set(info, "zombie.world.DictionaryInfo", "isModded", !entry[1].equals("pz-vanilla"));
            set(info, "zombie.world.DictionaryInfo", "existsAsVanilla", entry[1].equals("pz-vanilla"));
            set(info, "zombie.world.DictionaryInfo", "obsolete", Boolean.parseBoolean(entry[2]));
            list.put(entry[0], info);
        }
        Method parse = dc.getDeclaredMethod("parseInfoLoadList", java.util.Map.class);
        parse.setAccessible(true);
        parse.invoke(data, list);
        ByteBuffer bb = ByteBuffer.allocate(8192);
        Method save = dc.getDeclaredMethod("saveToByteBuffer", ByteBuffer.class);
        save.setAccessible(true);
        save.invoke(data, bb);
        byte[] bytes = java.util.Arrays.copyOf(bb.array(), bb.position());
        out.println("dictionary items " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
    }

    static void one(File dir, String label, String gameMap) throws Exception {
        File file = new File(dir, label + "/map_ver.bin");
        file.getParentFile().mkdirs();
        try (FileOutputStream fos = new FileOutputStream(file);
             DataOutputStream output = new DataOutputStream(fos)) {
            output.writeInt(zombie.iso.IsoWorld.getWorldVersion());
            GameWindow.WriteString(output, gameMap);
        }
        byte[] bytes = Files.readAllBytes(file.toPath());
        System.out.println("map_ver " + label + " " + bytes.length + " "
            + java.util.HexFormat.of().formatHex(bytes));
    }

    static void initEmpty(File dir, java.io.PrintStream out) throws Exception {
        File cache = new File(dir, "init-cache");
        cache.mkdirs();
        ZomboidFileSystem.instance.setCacheDir(cache.getAbsolutePath());
        ZomboidFileSystem.instance.init();
        // 42.23: RandStandard builds its generator in its constructor (no init())
        Core.getInstance().setGameMode("Sandbox");
        Core.gameSaveWorld("dictionary-init");
        File save = new File(ZomboidFileSystem.instance.getCurrentSaveDir());
        save.mkdirs();
        WorldDictionary.setIsNewGame(true);
        WorldDictionary.init();
        byte[] bytes = Files.readAllBytes(new File(save, "WorldDictionary.bin").toPath());
        out.println("dictionary init-empty " + bytes.length + " "
            + java.util.HexFormat.of().formatHex(bytes));
        byte[] readable = Files.readAllBytes(new File(save, "WorldDictionaryReadable.lua").toPath());
        out.println("dictionary readable-empty " + readable.length + " "
            + java.util.HexFormat.of().formatHex(readable));
        out.println("dictionary transient-empty " + new File(save, "WorldDictionary.tmp").exists() + " "
            + new File(save, "WorldDictionaryLog.lua").exists());
    }

    static void playerDb(File dir, File source, java.io.PrintStream out) throws Exception {
        game = NewGameSaveProbe.class.getClassLoader();
        Core.gameSaveWorld("playerdb");
        File save = new File(ZomboidFileSystem.instance.getCurrentSaveDir());
        save.mkdirs();
        Class<?> rowClass = Class.forName("zombie.savefile.PlayerDB$PlayerData");
        Constructor<?> ctor = rowClass.getDeclaredConstructor();
        ctor.setAccessible(true);
        Object row = ctor.newInstance();
        org.sqlite.SQLiteConfig config = new org.sqlite.SQLiteConfig();
        config.setReadOnly(true);
        try (var db = config.createConnection("jdbc:sqlite:" + source.getAbsolutePath());
             var query = db.prepareStatement("SELECT x,y,z,worldversion,data,isDead,name FROM localPlayers WHERE id=1");
             var result = query.executeQuery()) {
            if (!result.next()) throw new IllegalStateException("source player missing");
            set(row, rowClass.getName(), "sqlId", 1);
            set(row, rowClass.getName(), "x", result.getFloat(1));
            set(row, rowClass.getName(), "y", result.getFloat(2));
            set(row, rowClass.getName(), "z", result.getFloat(3));
            set(row, rowClass.getName(), "worldVersion", result.getInt(4));
            set(row, rowClass.getName(), "byteBuffer", ByteBuffer.wrap(result.getBytes(5)));
            set(row, rowClass.getName(), "isDead", result.getBoolean(6));
            set(row, rowClass.getName(), "name", result.getString(7));
        }
        PlayerDB.setAllow(true);
        Object playerDb = PlayerDB.getInstance();
        Object store = get(playerDb, "zombie.savefile.PlayerDB", "store");
        Method saveRow = store.getClass().getDeclaredMethod("save", rowClass);
        saveRow.setAccessible(true);
        saveRow.invoke(store, row);
        byte[] bytes = Files.readAllBytes(new File(save, "players.db").toPath());
        out.println("playerdb file " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
    }

    static void idManager(java.io.PrintStream out) throws Exception {
        Core.gameSaveWorld("id-manager");
        File save = new File(ZomboidFileSystem.instance.getCurrentSaveDir());
        save.mkdirs();
        ObjectIDManager.getInstance().clear();
        ObjectIDManager.getInstance().checkForSaveDataFile(true);
        byte[] bytes = Files.readAllBytes(new File(save, "id_manager_data.bin").toPath());
        out.println("id_manager new " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
    }

    static void mapMeta(File dir, java.io.PrintStream out) throws Exception {
        IsoMetaGrid grid = new IsoMetaGrid();
        set(grid, "zombie.iso.IsoMetaGrid", "minX", 0);
        set(grid, "zombie.iso.IsoMetaGrid", "minY", 0);
        set(grid, "zombie.iso.IsoMetaGrid", "maxX", 1);
        set(grid, "zombie.iso.IsoMetaGrid", "maxY", 1);
        set(grid, "zombie.iso.IsoMetaGrid", "grid", new IsoMetaCell[2][2]);
        ByteBuffer buffer = ByteBuffer.allocate(1024);
        grid.save(buffer);
        byte[] bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        File file = new File(dir, "mapmeta-empty/map_meta.bin");
        file.getParentFile().mkdirs();
        Files.write(file.toPath(), bytes);
        out.println("map_meta empty " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
        IsoMetaCell cell = new IsoMetaCell(0, 0);
        cell.info = new LotHeader(0, 0);
        RoomDef room = new RoomDef(1L, "kitchen");
        room.metaId = 0x123456789L;
        room.explored = true;
        room.lightsActive = true;
        room.doneSpawn = false;
        room.setRoofFixed(true);
        cell.roomList.add(room);
        RoomDef transientRoom = new RoomDef(2L, "temporary");
        transientRoom.userDefined = true;
        cell.roomList.add(transientRoom);
        BuildingDef building = new BuildingDef();
        building.metaId = 0x23456789aL;
        building.alarmed = true;
        building.setKeyId(44123);
        building.seen = true;
        building.hasBeenVisited = true;
        building.lootRespawnHour = 18;
        building.alarmDecay = 77;
        cell.buildings.add(building);
        cell.buildings.add(new BuildingDef(true));
        grid.setCell(0, 0, cell);
        buffer.clear();
        grid.save(buffer);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        file = new File(dir, "mapmeta-populated/map_meta.bin");
        file.getParentFile().mkdirs();
        Files.write(file.toPath(), bytes);
        out.println("map_meta populated " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
    }

    static void mapTime(File dir, java.io.PrintStream out) throws Exception {
        GameTime time = GameTime.getInstance();
        set(time, "zombie.GameTime", "multiplier", 1.25f);
        set(time, "zombie.GameTime", "nightsSurvived", 2);
        set(time, "zombie.GameTime", "targetZombies", 743);
        set(time, "zombie.GameTime", "lastTimeOfDay", 8.5f);
        set(time, "zombie.GameTime", "timeOfDay", 9.75f);
        set(time, "zombie.GameTime", "day", 12);
        set(time, "zombie.GameTime", "month", 6);
        set(time, "zombie.GameTime", "year", 1993);
        set(time, "zombie.GameTime", "table", null);
        set(time, "zombie.GameTime", "helicopterDay1", 7);
        set(time, "zombie.GameTime", "helicopterTime1Start", 15);
        set(time, "zombie.GameTime", "helicopterTime1End", 18);
        Core.getInstance().setPoisonousBerry("Base.Berry");
        Core.getInstance().setPoisonousMushroom("Base.Mushroom");
        ClimateManager climate = ClimateManager.getInstance();
        set(climate, "zombie.iso.weather.ClimateManager", "simplexOffsetA", 123.0);
        set(climate, "zombie.iso.weather.ClimateManager", "simplexOffsetB", 8123.0);
        set(climate, "zombie.iso.weather.ClimateManager", "simplexOffsetC", -456.0);
        set(climate, "zombie.iso.weather.ClimateManager", "simplexOffsetD", -8765.0);
        set(climate, "zombie.iso.weather.ClimateManager", "modDataTable", null);
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        try (DataOutputStream output = new DataOutputStream(bytes)) { time.save(output); }
        File file = new File(dir, "maptime/map_t.bin");
        file.getParentFile().mkdirs();
        Files.write(file.toPath(), bytes.toByteArray());
        out.println("map_t new " + bytes.size() + " " + java.util.HexFormat.of().formatHex(bytes.toByteArray()));
    }

    static void playerFields(File dir, java.io.PrintStream out) throws Exception {
        Stats stats = new Stats();
        stats.set(CharacterStat.HUNGER, 0.375f);
        stats.set(CharacterStat.PANIC, 43.25f);
        stats.set(CharacterStat.BOREDOM, 200.0f);
        stats.set(CharacterStat.TEMPERATURE, 19.0f);
        ByteBuffer statsBuffer = ByteBuffer.allocate(1024);
        stats.save(statsBuffer);
        byte[] statsBytes = java.util.Arrays.copyOf(statsBuffer.array(), statsBuffer.position());
        out.println("player stats " + statsBytes.length + " " + java.util.HexFormat.of().formatHex(statsBytes));
        CharacterTraits traits = new CharacterTraits();
        traits.add(CharacterTrait.SLOW_READER);
        traits.add(CharacterTrait.BRAVE);
        traits.add(CharacterTrait.SLOW_READER);
        ByteBuffer traitBuffer = ByteBuffer.allocate(1024);
        traits.save(traitBuffer);
        byte[] traitBytes = java.util.Arrays.copyOf(traitBuffer.array(), traitBuffer.position());
        out.println("player traits " + traitBytes.length + " " + java.util.HexFormat.of().formatHex(traitBytes));
        Nutrition nutrition = new Nutrition(null);
        nutrition.setCalories(1234.5f);
        nutrition.setProteins(-12.25f);
        nutrition.setLipids(44.5f);
        nutrition.setCarbohydrates(9.75f);
        nutrition.setWeight(72.25);
        ByteBuffer buffer = ByteBuffer.allocate(8192);
        nutrition.save(buffer);
        byte[] bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        out.println("player nutrition " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
        Fitness fitness = new Fitness(null);
        @SuppressWarnings("unchecked")
        java.util.Map<String, Float> inc = (java.util.Map<String, Float>)get(fitness, "zombie.characters.BodyDamage.Fitness", "stiffnessIncMap");
        inc.put("arms", 1.5f);
        inc.put("legs", 2.25f);
        @SuppressWarnings("unchecked")
        java.util.Map<String, Integer> timer = (java.util.Map<String, Integer>)get(fitness, "zombie.characters.BodyDamage.Fitness", "stiffnessTimerMap");
        timer.put("arms", 11);
        @SuppressWarnings("unchecked")
        java.util.Map<String, Float> regularity = (java.util.Map<String, Float>)get(fitness, "zombie.characters.BodyDamage.Fitness", "regularityMap");
        regularity.put("pushups", 0.375f);
        @SuppressWarnings("unchecked")
        java.util.List<String> body = (java.util.List<String>)get(fitness, "zombie.characters.BodyDamage.Fitness", "bodypartToIncStiffness");
        body.add("arms");
        body.add("legs");
        @SuppressWarnings("unchecked")
        java.util.Map<String, Long> exe = (java.util.Map<String, Long>)get(fitness, "zombie.characters.BodyDamage.Fitness", "exeTimer");
        exe.put("pushups", 123456789L);
        buffer.clear();
        fitness.save(buffer);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        out.println("player fitness " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
        zombie.SoundManager.instance = new zombie.SoundManager();
        zombie.characters.SurvivorDesc.HairCommonColors.add(zombie.core.ImmutableColor.black);
        zombie.core.skinnedmodel.population.HairStyles.instance = new zombie.core.skinnedmodel.population.HairStyles();
        zombie.core.skinnedmodel.population.BeardStyles.instance = new zombie.core.skinnedmodel.population.BeardStyles();
        zombie.core.skinnedmodel.population.PopTemplateManager.instance.init();
        zombie.Lua.LuaManager.init();
        IsoPlayer bodyPlayer = new IsoPlayer(new IsoCell(1, 1));
        var bodyDamage = bodyPlayer.getBodyDamage();
        set(bodyDamage, "zombie.characters.BodyDamage.BodyDamage", "catchACold", 0.75f);
        set(bodyDamage, "zombie.characters.BodyDamage.BodyDamage", "painReduction", 2.25f);
        var part = bodyDamage.getBodyParts().get(0);
        set(part, "zombie.characters.BodyDamage.BodyPart", "bandaged", true);
        set(part, "zombie.characters.BodyDamage.BodyPart", "bandageLife", 3.5f);
        set(part, "zombie.characters.BodyDamage.BodyPart", "infectedWound", true);
        set(part, "zombie.characters.BodyDamage.BodyPart", "woundInfectionLevel", 0.25f);
        set(part, "zombie.characters.BodyDamage.BodyPart", "splint", true);
        set(part, "zombie.characters.BodyDamage.BodyPart", "splintFactor", 0.5f);
        set(part, "zombie.characters.BodyDamage.BodyPart", "cutTime", 2.5f);
        set(part, "zombie.characters.BodyDamage.BodyPart", "wetness", 10.0f);
        set(part, "zombie.characters.BodyDamage.BodyPart", "stiffness", 20.0f);
        buffer.clear();
        bodyDamage.save(buffer);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        out.println("player body " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
        var xp = bodyPlayer.getXp();
        set(xp, "zombie.characters.IsoGameCharacter$XP", "totalXp", 13.5f);
        set(xp, "zombie.characters.IsoGameCharacter$XP", "level", 1);
        @SuppressWarnings("unchecked")
        java.util.Map<zombie.characters.skills.PerkFactory.Perk, Float> xpMap =
            (java.util.Map<zombie.characters.skills.PerkFactory.Perk, Float>)get(xp, "zombie.characters.IsoGameCharacter$XP", "xpMap");
        xpMap.put(zombie.characters.skills.PerkFactory.Perks.Cooking, 12.25f);
        @SuppressWarnings("unchecked")
        java.util.Map<zombie.characters.skills.PerkFactory.Perk, zombie.characters.IsoGameCharacter.XPMultiplier> multipliers =
            (java.util.Map<zombie.characters.skills.PerkFactory.Perk, zombie.characters.IsoGameCharacter.XPMultiplier>)get(xp, "zombie.characters.IsoGameCharacter$XP", "xpMapMultiplier");
        var multiplier = new zombie.characters.IsoGameCharacter.XPMultiplier();
        multiplier.multiplier = 1.5f;
        multiplier.minLevel = 2;
        multiplier.maxLevel = 3;
        multipliers.put(zombie.characters.skills.PerkFactory.Perks.Cooking, multiplier);
        buffer.clear();
        xp.save(buffer);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        out.println("player xp " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
        var desc = new zombie.characters.SurvivorDesc(true);
        set(desc, "zombie.characters.SurvivorDesc", "id", 7);
        desc.setForename("Mia");
        desc.setSurname("Trace");
        desc.setTorso("FemaleBody01");
        desc.setFemale(true);
        desc.setCharacterProfession(zombie.scripting.objects.CharacterProfession.UNEMPLOYED);
        desc.getExtras().add("Base.ExtraOne");
        desc.getExtras().add("Base.ExtraTwo");
        desc.getXPBoostMap().put(zombie.characters.skills.PerkFactory.Perks.Cooking, 2);
        desc.setVoicePrefix("VoiceFemale");
        desc.setVoicePitch(1.125f);
        desc.setVoiceType(2);
        buffer.clear();
        desc.save(buffer);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        out.println("player descriptor " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
        var human = bodyPlayer.getHumanVisual();
        set(human, "zombie.core.skinnedmodel.visual.HumanVisual", "hairColor", new zombie.core.ImmutableColor(31, 63, 127));
        set(human, "zombie.core.skinnedmodel.visual.HumanVisual", "beardColor", null);
        set(human, "zombie.core.skinnedmodel.visual.HumanVisual", "skinColor", new zombie.core.ImmutableColor(255, 200, 150));
        set(human, "zombie.core.skinnedmodel.visual.HumanVisual", "hairModel", "Long");
        set(human, "zombie.core.skinnedmodel.visual.HumanVisual", "beardModel", null);
        set(human, "zombie.core.skinnedmodel.visual.HumanVisual", "skinTextureName", "FemaleBody01");
        set(human, "zombie.core.skinnedmodel.visual.HumanVisual", "bodyHair", 3);
        set(human, "zombie.core.skinnedmodel.visual.HumanVisual", "skinTexture", 2);
        set(human, "zombie.core.skinnedmodel.visual.HumanVisual", "zombieRotStage", 0);
        human.setNonAttachedHair("LooseHair");
        var visual = new zombie.core.skinnedmodel.visual.ItemVisual();
        set(visual, "zombie.core.skinnedmodel.visual.ItemVisual", "fullType", "Base.Shirt");
        set(visual, "zombie.core.skinnedmodel.visual.ItemVisual", "clothingItemName", "Shirt");
        set(visual, "zombie.core.skinnedmodel.visual.ItemVisual", "baseTexture", 2);
        human.getBodyVisuals().add(visual);
        buffer.clear();
        human.save(buffer);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        out.println("player humanvisual " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
        zombie.inventory.ItemContainer empty = new zombie.inventory.ItemContainer();
        buffer.clear();
        empty.save(buffer);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        out.println("player inventory-empty " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
        empty.type = "inventory";
        empty.explored = true;
        empty.setHasBeenLooted(true);
        empty.setCapacity(17);
        buffer.clear();
        empty.save(buffer);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        out.println("player inventory-flags " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
        buffer.clear();
        bodyPlayer.getPlayerCraftHistory().save(buffer);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        out.println("player craft-empty " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
        bodyPlayer.getPlayerCraftHistory().addCraftHistoryCraftedEvent("R\u00e9cipe \ud83c\udf72");
        buffer.clear();
        bodyPlayer.getPlayerCraftHistory().save(buffer);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        out.println("player craft-one " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
        buffer.clear();
        bodyPlayer.getCheats().save(buffer, false);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        out.println("player cheats-empty " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
        @SuppressWarnings("unchecked")
        java.util.EnumSet<zombie.characters.CheatType> cheatSet =
            (java.util.EnumSet<zombie.characters.CheatType>)get(bodyPlayer.getCheats(), "zombie.characters.PlayerCheats", "cheats");
        cheatSet.add(zombie.characters.CheatType.BRUSH_TOOL);
        cheatSet.add(zombie.characters.CheatType.UNLIMITED_CARRY);
        buffer.clear();
        bodyPlayer.getCheats().save(buffer, false);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        out.println("player cheats-two " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));

        ComboItem plain = new ComboItem("Base", "Plain", "Plain", "");
        plain.id = 4242;
        plain.setUses(3);
        plain.setCondition(7, false);
        plain.setFavorite(true);
        buffer = ByteBuffer.allocate(65536);
        plain.saveWithSize(buffer, false);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        out.println("player item-plain " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
        Clothing shirt = new Clothing("Base", "Shirt", "Shirt", "", null, "ShirtSprite");
        shirt.id = 4244;
        shirt.setDirtiness(12.5f);
        shirt.setBloodLevel(3.25f);
        shirt.setWetness(27.5f);
        var itemVisual = new zombie.core.skinnedmodel.visual.ItemVisual();
        itemVisual.setItemType("Base.Shirt");
        itemVisual.setClothingItemName("Shirt");
        itemVisual.setBaseTexture(2);
        var visualField = zombie.inventory.InventoryItem.class.getDeclaredField("visual");
        visualField.setAccessible(true);
        visualField.set(shirt, itemVisual);
        var updateField = Clothing.class.getDeclaredField("lastWetnessUpdate");
        updateField.setAccessible(true);
        updateField.setFloat(shirt, 2.5f);
        shirt.addPatchForSync(2, 10, 1, true);
        buffer.clear();
        shirt.saveWithSize(buffer, false);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        out.println("player item-clothing " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
        IsoPlayer newPlayer = new IsoPlayer(new IsoCell(1, 1));
        newPlayer.setDescriptor(desc);
        ByteBuffer playerBuffer = ByteBuffer.allocate(65536);
        newPlayer.save(playerBuffer, false);
        bytes = java.util.Arrays.copyOf(playerBuffer.array(), playerBuffer.position());
        Files.write(new File(dir, "new-player.blob").toPath(), bytes);
        out.println("player blob-empty " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
        out.println("player new-constructor " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
        newPlayer.getInventory().AddItem(plain);
        ComboItem same = new ComboItem("Base", "Plain", "Plain", "");
        same.id = 4243;
        same.setUses(3);
        same.setCondition(7, false);
        same.setFavorite(true);
        newPlayer.getInventory().AddItem(same);
        playerBuffer.clear();
        newPlayer.save(playerBuffer, false);
        bytes = java.util.Arrays.copyOf(playerBuffer.array(), playerBuffer.position());
        Files.write(new File(dir, "new-player-plain.blob").toPath(), bytes);
        out.println("player blob-plain " + bytes.length + " " + java.util.HexFormat.of().formatHex(bytes));
    }

    public static void main(String[] args) throws Exception {
        File dir = new File(args[0]);
        one(dir, "rosewood", "Muldraugh, KY");
        one(dir, "map-list", "Brandenburg, KY;Echo Creek, KY;Muldraugh, KY");
        one(dir, "empty", "");
        one(dir, "null", null);
        one(dir, "utf16", "Caf\u00e9 \u20ac \ud83d\ude00");
        java.io.PrintStream out = System.out;
        System.setOut(System.err);
        dictionary(dir, "empty", null, out);
        dictionary(dir, "loaded", new File(args[1]), out);
        dictionaryItems(out);
        initEmpty(dir, out);
        playerDb(dir, new File(args[2]), out);
        idManager(out);
        mapMeta(dir, out);
        mapTime(dir, out);
        playerFields(dir, out);
    }
}
