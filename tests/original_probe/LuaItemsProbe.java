import java.io.PrintStream;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.Path;
import se.krka.kahlua.luaj.compiler.LuaCompiler;
import zombie.Lua.LuaManager;
import zombie.ZomboidFileSystem;
import zombie.characters.IsoPlayer;
import zombie.inventory.ItemContainer;
import zombie.inventory.types.InventoryContainer;
import zombie.iso.IsoCell;
import zombie.iso.IsoWorld;

/**
 * luaitems: what Lua does to a player's items. The ORIGINAL loads player 1 of PZ_SAVE, gives it bags in bags, food,
 * tools and drainables, saves it back into the scratch copy of players.db and loads that again; then the script
 * args[2] runs on it, at the save's time (its map_t.bin). pz-dump luaitems loads the same players.db in a Lua session and runs the same script. The output
 * is what the script passes to its global `emit`.
 */
public final class LuaItemsProbe {
    static void fill(ItemContainer c, String... types) {
        for (String type : types)
            if (c.AddItem(type) == null) throw new IllegalStateException("no item " + type);
    }

    static ItemContainer bag(ItemContainer c, String type) {
        return ((InventoryContainer) c.AddItem(type)).getInventory();
    }

    /** luabody: a different set of injuries on each body part, clothes with holes and patches, XP and temperatures. */
    static void hurt(IsoPlayer player) throws Exception {
        java.util.Random r = new java.util.Random(11L);
        for (var b : player.getBodyDamage().getBodyParts()) {
            int k = b.getIndex();
            b.SetHealth(100.0F - r.nextInt(6));
            if (k % 8 == 1) b.setBiteTime(r.nextFloat() * 20.0F);
            if (k % 8 == 2) b.setScratchTime(r.nextFloat() * 20.0F);
            if (k % 8 == 3) b.setCutTime(r.nextFloat() * 20.0F);
            if (k % 8 == 4) b.setDeepWounded(true);
            if (k % 8 == 5) b.setFractureTime(r.nextFloat() * 50.0F);
            if (k % 8 == 6) { b.setBurnTime(r.nextFloat() * 50.0F); b.setLastTimeBurnWash(r.nextFloat() * 9.0F); }
            if (k % 8 == 7) b.setBleedingTime(r.nextFloat() * 10.0F);
            if (k > 8) b.setScratched(true, true);
            if (k > 12) b.setBandaged(true, r.nextFloat() * 10.0F, k > 14, "Base.Bandage");
            b.setStiffness(r.nextFloat() * 80.0F);
            b.setAdditionalPain(r.nextFloat() * 30.0F);
            if (k == 15) { b.setSplint(true, 1.5F); b.setSplintItem("Base.Splint"); }
        }
        var heat = player.getBodyDamage().getThermoregulator();
        for (String f : new String[] {"setPoint", "metabolicRate", "metabolicRateReal", "metabolicTarget", "bodyHeatDelta", "coreHeatDelta"}) {
            var field = heat.getClass().getDeclaredField(f);
            field.setAccessible(true);
            field.setFloat(heat, r.nextFloat() * 5.0F);
        }
        for (int i = 0; i < heat.getNodeSize(); i++) {
            for (String f : new String[] {"celcius", "skinCelcius", "heatDelta", "primaryDelta", "secondaryDelta", "insulation",
                "windresist", "bodyWetness", "clothingWetness"}) {
                var field = heat.getNode(i).getClass().getDeclaredField(f);
                field.setAccessible(true);
                field.setFloat(heat.getNode(i), f.endsWith("elcius") ? 18.0F + r.nextFloat() * 26.0F : r.nextFloat() * 4.0F - 1.5F);
            }
        }
        int n = 0;
        for (var perk : zombie.characters.skills.PerkFactory.PerkList) {
            n++;
            if (n % 3 == 0) player.getXp().addXpMultiplier(perk, 1.0F + n * 0.25F, 1, 4);
            if (n % 4 == 0) player.getDescriptor().getXPBoostMap().put(perk, n % 5);
            if (n % 2 == 0) player.getXp().AddXPNoMultiplier(perk, n * 7.5F);
        }
        for (String type : new String[] {"Base.Jacket_Leather", "Base.Trousers_Denim", "Base.Gloves_LeatherGloves", "Base.Shoes_ArmyBoots",
            "Base.Scarf_White", "Base.Hat_CrashHelmet"}) {
            var c = (zombie.inventory.types.Clothing) player.getInventory().AddItem(type);
            player.setWornItem(c.getBodyLocation(), c);
        }
        var jacket = (zombie.inventory.types.Clothing) player.getInventory().getFirstType("Jacket_Leather");
        jacket.getVisual().setHole(zombie.characterTextures.BloodBodyPartType.ForeArm_L);
        var patches = zombie.inventory.types.Clothing.class.getDeclaredField("patches");
        patches.setAccessible(true);
        var map = new java.util.HashMap<Integer, zombie.inventory.types.Clothing.ClothingPatch>();
        map.put(6, new zombie.inventory.types.Clothing.ClothingPatch(5, 3, false));
        map.put(5, new zombie.inventory.types.Clothing.ClothingPatch(8, 2, true));
        patches.set(jacket, map);
        ((zombie.inventory.types.Clothing) player.getInventory().getFirstType("Gloves_LeatherGloves")).setCondition(0);
    }

    /** luatreatment: what the treatments of the Health tab use, some of it in the bag. */
    static void medicine(ItemContainer inv, ItemContainer bag) {
        fill(inv, "Base.Bandage", "Base.Bandage", "Base.AlcoholBandage", "Base.RippedSheetsDirty", "Base.RippedSheets", "Base.RippedSheets",
            "Base.Bandaid", "Base.Disinfectant", "Base.AlcoholWipes", "Base.Whiskey", "Base.WaterBottle", "Base.Needle", "Base.Thread",
            "Base.SutureNeedle", "Base.SutureNeedle", "Base.Tweezers", "Base.Splint", "Base.Plank", "Base.TreeBranch2",
            "Base.PlantainCataplasm", "Base.ComfreyCataplasm", "Base.WildGarlicCataplasm", "Base.AlcoholedCottonBalls",
            "Base.DenimStrips", "Base.LeatherStrips");
        fill(bag, "Base.Bandage", "Base.SutureNeedleHolder");
        inv.AddItem("Base.Bandage").setInfected(true);
        // one use left: the next one empties it
        inv.AddItem("Base.Thread").setCurrentUses(1);
    }

    /** luameal: pills, drinks and the foods that leave something behind. */
    static void meals(ItemContainer inv) {
        for (int i = 0; i < 3; i++)
            fill(inv, "Base.PillsBeta", "Base.PillsAntiDep", "Base.PillsSleepingTablets", "Base.Pills", "Base.PillsVitamins",
                "Base.RatPoison", "Base.CorrectionFluid", "Base.WaterBottle", "Base.PopBottle", "Base.Whiskey", "Base.BeerBottle",
                "Base.Wine", "Base.Bleach", "Base.Milk", "Base.JuiceBox", "Base.Mugl", "Base.CannedCornOpen", "Base.OpenBeans",
                "Base.Pop");
        inv.AddItem("Base.PillsVitamins").setCurrentUses(1);
        var tainted = inv.AddItem("Base.WaterBottle").getFluidContainer();
        tainted.Empty();
        tainted.addFluid(zombie.entity.components.fluids.FluidType.TaintedWater, 0.6F);
        var mixed = inv.AddItem("Base.WaterBottle").getFluidContainer();
        mixed.adjustAmount(0.5F);
        mixed.addFluid(zombie.entity.components.fluids.FluidType.TaintedWater, 0.3F);
    }

    /** luacraft: tools and materials of the hand recipes, some of them in the bag, in the states a recipe tests. */
    static void materials(ItemContainer inv, ItemContainer bag) {
        fill(inv, "Base.Plank", "Base.Plank", "Base.Plank", "Base.Plank", "Base.Log", "Base.Saw", "Base.Scissors", "Base.Sheet",
            "Base.Sheet", "Base.RippedSheets", "Base.RippedSheets", "Base.RippedSheets", "Base.RippedSheetsDirty", "Base.Rope",
            "Base.Twine", "Base.TreeBranch2", "Base.TreeBranch2", "Base.LongStick", "Base.SharpedStone", "Base.FlatStone",
            "Base.StoneAxeHead", "Base.NailsBox", "Base.ScrewsBox", "Base.Bullets9mmBox", "Base.TinOpener", "Base.TinnedBeans",
            "Base.CannedCorn", "Base.CannedCorn", "Base.WaterBottle", "Base.PopBottle", "Base.Whiskey", "Base.Bandage", "Base.Disinfectant",
            "Base.Needle", "Base.Thread", "Base.DuctTape", "Base.HuntingKnife", "Base.Bread", "Base.Cheese", "Base.Tomato", "Base.Lettuce",
            "Base.Bowl", "Base.Notebook", "Base.SheetPaper2", "Base.Torch", "Base.Newspaper", "Base.Pistol", "Base.9mmClip",
            "Base.Jacket_Leather", "Base.Trousers_Denim", "Base.Shovel", "Base.Woodglue", "Base.Wire", "Base.Pot", "Base.Garbagebag",
            "Base.Pillow", "Base.Money", "Base.CigarettePack", "Base.Matches", "Base.Flour2", "Base.BaseballBat");
        fill(bag, "Base.Plank", "Base.RippedSheets", "Base.Nails", "Base.Nails", "Base.Nails", "Base.Nails", "Base.Nails", "Base.Screws",
            "Base.Thread", "Base.TinnedBeans");
        inv.AddItem("Base.Thread").setCurrentUses(1);
        inv.AddItem("Base.CannedCorn").setFavorite(true);
        inv.AddItem("Base.RippedSheets").setFavorite(true);
    }

    public static void main(String[] args) {
        try {
            run(args);
        } catch (Throwable failure) {
            failure.printStackTrace(System.err);
            System.exit(1);
        }
    }

    /**
     * InputScript.itemTags is a HashSet of ItemTag, which has no hashCode of its own: the original's order changes from
     * one run to the next, and with it the order of a line's items. Here each set keeps the order of its script line.
     */
    private static void orderTags() throws Exception {
        java.lang.reflect.Field tags = zombie.scripting.entity.components.crafting.InputScript.class.getDeclaredField("itemTags");
        tags.setAccessible(true);
        for (var recipe : zombie.scripting.ScriptManager.instance.getAllCraftRecipes()) {
            for (var input : recipe.getInputs()) {
                for (var line : new zombie.scripting.entity.components.crafting.InputScript[] { input, input.getConsumeFromItemScript() }) {
                    if (line == null) continue;
                    var old = (java.util.Set<zombie.scripting.objects.ItemTag>) tags.get(line);
                    if (old.size() < 2) continue;
                    var ordered = new java.util.LinkedHashSet<zombie.scripting.objects.ItemTag>();
                    String s = line.getOriginalLine();
                    s = s.substring(s.indexOf("tags[") + 5);
                    for (String tag : s.substring(0, s.indexOf("]")).split(";")) {
                        ordered.add(zombie.scripting.objects.ItemTag.get(zombie.scripting.objects.ResourceLocation.of(tag)));
                    }
                    if (!ordered.equals(old)) throw new IllegalStateException(line.getOriginalLine());
                    tags.set(line, ordered);
                }
            }
        }
    }

    static void run(String[] args) throws Exception {
        PrintStream result = System.out;
        System.setOut(System.err);
        zombie.core.Core.soundDisabled = true; // -nosound: the DummyCharacterSoundEmitter
        IsoPlayer player = SavePlayerProbe.load(args);
        // what GameLoadingState does for a world: the hands register entities; the server Lua has AcceptItemFunction
        zombie.entity.GameEntityManager.Init(IsoWorld.getWorldVersion());
        LuaManager.LoadDirBase("server");
        zombie.ZomboidGlobals.Load();
        PlayerInitProbe.seed(42L);
        ItemContainer inv = player.getInventory();
        fill(inv, "Base.Axe", "Base.Hammer", "Base.KitchenKnife", "Base.Apple", "Base.Apple", "Base.Battery");
        ItemContainer school = bag(inv, "Base.Bag_Schoolbag");
        fill(school, "Base.Apple", "Base.Nails", "Base.Nails", "Base.Screwdriver");
        ItemContainer fanny = bag(school, "Base.Bag_FannyPackFront");
        fill(fanny, "Base.Pencil", "Base.Apple", "Base.Battery");
        fill(bag(inv, "Base.Bag_FannyPackFront"), "Base.Pen");
        fill(inv, "Base.Book", "Base.Nails");
        inv.AddItem("Base.KitchenKnife").setBroken(true);
        // for the timed actions: foods in several states, clothes, lights
        fill(inv, "Base.Steak", "Base.Egg", "Base.LemonGrass", "Base.Millipede", "Base.BerryGeneric1", "Base.CigaretteSingle",
            "Base.MayonnaiseFull", "Base.Lighter", "Base.HandTorch", "Base.Hat_BaseballCap", "Base.Shoes_Black",
            "Base.Shirt_FormalWhite", "Base.Glasses", "Base.Glasses_Eyepatch_Left", "Base.BaseballBat", "Base.Orange");
        ((zombie.inventory.types.Food) inv.AddItem("Base.Steak")).setAge(20.0F);
        ((zombie.inventory.types.Food) inv.AddItem("Base.Steak")).setCooked(true);
        zombie.inventory.types.Food burnt = (zombie.inventory.types.Food) inv.AddItem("Base.Steak");
        burnt.setCooked(true);
        burnt.setBurnt(true);
        ((zombie.inventory.types.Food) inv.AddItem("Base.BerryGeneric1")).setPoisonPower(12);

        if (args[2].contains("luabody")) hurt(player);
        if (args[2].contains("luatreatment")) medicine(inv, school);
        if (args[2].contains("luacraft")) materials(inv, school);
        if (args[2].contains("luameal")) meals(inv);

        ByteBuffer bytes = ByteBuffer.allocate(1 << 20);
        player.save(bytes);
        bytes.flip();
        byte[] data = new byte[bytes.remaining()];
        bytes.get(data);
        Path db = Path.of(ZomboidFileSystem.instance.getCurrentSaveDir()).resolve("players.db");
        try (var connection = java.sql.DriverManager.getConnection("jdbc:sqlite:" + db);
             var update = connection.prepareStatement("UPDATE localPlayers SET data=?, worldversion=? WHERE id=1")) {
            update.setBytes(1, data);
            update.setInt(2, IsoWorld.getWorldVersion());
            if (update.executeUpdate() != 1) throw new IllegalStateException("players.db not updated");
        }
        // IsoWorld.init reads the save's clock and weather (map_t.bin) before its player
        Files.copy(Path.of(args[1]).resolve("map_t.bin"), db.resolveSibling("map_t.bin"),
            java.nio.file.StandardCopyOption.REPLACE_EXISTING);
        zombie.GameTime.getInstance().load();
        // GameTime.update keeps the calendar; the sleeping pills note their time by it
        if (args[2].contains("luameal")) zombie.GameTime.getInstance().getCalender();
        player = new IsoPlayer(IsoCell.getInstance());
        IsoPlayer.setInstance(player);
        IsoPlayer.players[0] = player;
        PlayerInitProbe.seed(1L);
        player.load(ByteBuffer.wrap(data), IsoWorld.getWorldVersion());

        if (args[2].contains("luatreatment") || args[2].contains("luacraft") || args[2].contains("luabreak")) {
            // in the world (isExistInTheWorld), or no treatment gives experience; a broken item's pieces fall on the square
            player.square = zombie.iso.IsoGridSquare.getNew(IsoCell.getInstance(), null, (int) player.getX(), (int) player.getY(), (int) player.getZ());
            player.square.getMovingObjects().add(player);
        }
        // IsoWorld.init: the recipes get their items
        if (args[2].contains("luacraft")) {
            orderTags();
            zombie.scripting.ScriptManager.instance.PostWorldDictionaryInit();
        }
        // GameWindow.init and IsoWorld.init: the entities get their style's name and icon, and their objects. This probe
        // loads no tile definitions, so the sprites the scripts name are made here, without properties.
        if (args[2].contains("luacraft_build")) {
            zombie.scripting.ScriptManager.instance.LoadedAfterLua();
            for (var e : zombie.scripting.ScriptManager.instance.getAllGameEntities()) {
                zombie.scripting.entity.components.spriteconfig.SpriteConfigScript c =
                    e.getComponentScriptFor(zombie.entity.ComponentType.SpriteConfig);
                if (c == null) continue;
                for (String s : c.getAllTileNames()) {
                    if (zombie.iso.sprite.IsoSpriteManager.instance.getSprite(s) == null) {
                        zombie.iso.sprite.IsoSpriteManager.instance.AddSprite(s);
                    }
                }
            }
            zombie.entity.components.spriteconfig.SpriteConfigManager.InitScriptsPostTileDef();
        }

        StringBuilder out = new StringBuilder();
        LuaManager.env.rawset("emit", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
            out.append(frame.get(0)).append('\n');
            return 0;
        });
        LuaManager.env.rawset("reseed", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
            try {
                ForageInitProbe.seed(zombie.core.random.RandStandard.INSTANCE, 1);
                ForageInitProbe.seed(zombie.core.random.RandLua.INSTANCE, 2);
            } catch (Exception e) {
                throw new RuntimeException(e);
            }
            return 0;
        });
        // Item.InstanceItem runs a script's OnCreate on the game's thread only
        zombie.GameWindow.gameThread = Thread.currentThread();
        var script = LuaCompiler.loadstring(Files.readString(Path.of(args[2])), "luaitems", LuaManager.env);
        Object[] r = LuaManager.caller.pcall(LuaManager.thread, script);
        if (r[0] != Boolean.TRUE) out.append("ERROR ").append(r[1]).append('\n');
        result.print(out);
        result.flush();
        Runtime.getRuntime().halt(0);
    }
}
