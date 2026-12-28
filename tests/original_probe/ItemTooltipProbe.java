import java.io.PrintStream;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import se.krka.kahlua.luaj.compiler.LuaCompiler;
import zombie.Lua.LuaManager;
import zombie.ZomboidFileSystem;
import zombie.characters.IsoPlayer;
import zombie.core.SpriteRenderer;
import zombie.inventory.InventoryItem;
import zombie.inventory.ItemContainer;
import zombie.inventory.types.*;
import zombie.iso.IsoCell;
import zombie.iso.IsoWorld;
import zombie.scripting.ScriptManager;
import zombie.scripting.objects.Item;

/**
 * itemtooltip: InventoryItem.DoTooltip on an ObjectTooltip and UIElement.DrawItemIcon. The ORIGINAL loads player 1 of
 * PZ_SAVE, gives it one item of every script type and a list of changed ones (worn, broken, cooked, attached, mixed...),
 * saves it into the scratch copy of players.db, loads it again and runs the script args[2] (tests/itemtooltip_script.lua).
 * The script's `drawn(full)` is what was queued for drawing since the last call: the lines of MenuDrawProbe.dump, or
 * their count and hash. pz-dump itemtooltip does the same in a client session on the same players.db.
 */
public final class ItemTooltipProbe {
    static ItemContainer inv;

    static InventoryItem add(String type) {
        InventoryItem i = inv.AddItem(type);
        if (i == null) throw new IllegalStateException("no item " + type);
        i.getModData().rawset("changed", Boolean.TRUE);
        return i;
    }

    static void changed(IsoPlayer player) throws Exception {
        for (int k = 0; k < 4; k++) {
            Food steak = (Food) add("Base.Steak");
            steak.setHeat(k == 0 ? 2.0F : 1.0F);
            if (k == 0) steak.setCookingTime(17.5F);
            if (k == 1) steak.setFreezingTime(40.0F);
            if (k == 2) { steak.setCooked(true); steak.setCookedInMicrowave(true); }
            if (k == 3) { steak.setCooked(true); steak.setBurnt(true); }
        }
        Food hot = (Food) add("Base.Steak");
        hot.setHeat(2.0F);
        hot.setCookingTime(hot.getMinutesToCook() + 9.0F);
        ((Food) add("Base.Steak")).setAge(20.0F);
        ((Food) add("Base.Apple")).setAge(6.0F);
        Food stew = (Food) add("Base.Salad");
        for (String t : new String[] {"Base.Tomato", "Base.Steak", "Base.Lettuce"}) stew.addExtraItem(t);
        stew.setSpices(new ArrayList<>(List.of("Base.Salt", "Base.Pepper")));
        ((Food) add("Base.Egg")).setMilkType("Cow");

        HandWeapon axe = (HandWeapon) add("Base.Axe");
        axe.setConditionNoSound(4);
        axe.setBloodLevel(0.4F);
        axe.setHaveBeenRepaired(3);
        HandWeapon knife = (HandWeapon) add("Base.KitchenKnife");
        if (knife.hasSharpness()) knife.setSharpness(0.35F);
        HandWeapon wood = (HandWeapon) add("Base.WoodAxe");
        if (wood.hasHeadCondition()) wood.setHeadCondition(3);
        wood.setTimesHeadRepaired(2);
        wood.setHaveBeenRepaired(1);
        HandWeapon pistol = (HandWeapon) add("Base.Pistol");
        pistol.setContainsClip(true);
        pistol.setCurrentAmmoCount(7);
        pistol.setRoundChambered(true);
        pistol.attachWeaponPart((WeaponPart) zombie.inventory.InventoryItemFactory.CreateItem("Base.RedDot"));
        pistol.attachWeaponPart((WeaponPart) zombie.inventory.InventoryItemFactory.CreateItem("Base.GunLight"));
        HandWeapon jammed = (HandWeapon) add("Base.AssaultRifle");
        jammed.setCurrentAmmoCount(12);
        jammed.setJammed(true);
        HandWeapon empty = (HandWeapon) add("Base.Pistol");
        empty.setCurrentAmmoCount(3);
        add("Base.9mmClip").setCurrentAmmoCount(5);
        InventoryItem rod = add("Base.FishingRod");
        rod.getModData().rawset("fishing_LineCondition", 0.45);
        rod.getModData().rawset("fishing_LineType", "PremiumFishingLine");
        rod.getModData().rawset("fishing_Lure", "Base.Worm");

        String[] clothes = {"Base.Jacket_Leather", "Base.Trousers_Denim", "Base.Gloves_LeatherGloves", "Base.Shoes_ArmyBoots",
            "Base.Hat_CrashHelmet", "Base.Scarf_White"};
        for (int k = 0; k < clothes.length; k++) {
            Clothing worn = (Clothing) add(clothes[k]);
            worn.setWetness(k * 17.0F);
            for (int b = 0; b < zombie.characterTextures.BloodBodyPartType.MAX.index(); b += k + 1) {
                var part = zombie.characterTextures.BloodBodyPartType.FromIndex(b);
                worn.setBlood(part, k * 0.15F);
                worn.setDirt(part, 0.7F - k * 0.1F);
            }
            worn.getVisual().setHole(zombie.characterTextures.BloodBodyPartType.ForeArm_L);
            if (k == 2) worn.setConditionNoSound(0);
            player.setWornItem(worn.getBodyLocation(), worn);
        }
        // what replaces the worn ones, unworn
        for (String t : new String[] {"Base.Jacket_Padded", "Base.Shorts_LongDenim", "Base.Gloves_FingerlessGloves", "Base.Shoes_Black",
            "Base.Hat_BaseballCap"}) add(t);
        InventoryItem mask = add("Base.Hat_GasMask");
        mask.getModData().rawset("filterType", "Base.GasmaskFilter");
        mask.getModData().rawset("usedDelta", 0.6);

        Literature book = (Literature) add("Base.BookCarpentry1");
        player.setAlreadyReadPages("Base.BookCarpentry1", 33);
        book.setAlreadyReadPages(33);
        add("Base.ElectronicsMag1");
        player.learnRecipe("Generator");
        add("Base.ElectronicsMag4");
        InventoryItem magazine = add("Base.Magazine");
        magazine.getModData().rawset("literatureTitle", "A title");
        player.addReadLiterature("A title");
        add("Base.Magazine").getModData().rawset("learnedRecipe", "Make Noise Maker");

        String[][] mixes = {{"Water"}, {"Water", "TaintedWater"}, {"TaintedWater"}, {"Coffee", "Bleach"}, {"Beer", "Whiskey", "Water"},
            {"CowMilk", "Water", "TaintedWater", "Coffee"}, {}};
        for (String[] mix : mixes) {
            var f = add("Base.WaterBottle").getFluidContainer();
            f.Empty();
            for (int k = 0; k < mix.length; k++) f.addFluid(mix[k], 0.13F + 0.07F * k);
        }
        var bucket = add("Base.Bucket").getFluidContainer();
        bucket.Empty();
        bucket.addFluid("Petrol", 5.55F);

        ((AlarmClock) add("Base.AlarmClock2")).setAlarmSet(true);
        InventoryItem remote = add("Base.RemoteCraftedV1");
        remote.setRemoteControlID(4321);
        add("Base.HammerStone").setAttachedSlot(1);
        InventoryItem hand = add("Base.Hammer");
        player.setPrimaryHandItem(hand);
        add("Base.Battery").setCurrentUses(3);
        InventoryItem map = add("Base.MuldraughMap");
        player.addReadPrintMedia(((MapItem) map).getMediaId());
        add("Base.CompassDirectional");
        InventoryItem unwanted = add("Base.Spoon");
        player.getModData().rawset("itemUnwanted:Base.Spoon", Boolean.TRUE);
        InventoryItem tip = add("Base.Fork");
        tip.getModData().rawset("Tooltip", "Tooltip_NoTank");
        tip.getModData().rawset("itemNoRecipes", player.getDescriptor().getForename() + " " + player.getDescriptor().getSurname());
        var radio = zombie.radio.ZomboidRadio.getInstance().getRecordedMedia();
        for (String t : new String[] {"Base.VHS_Retail", "Base.VHS_Home", "Base.Disc_Retail"}) {
            InventoryItem tape = add(t);
            tape.setRecordedMediaData(radio.getAllMediaForType((byte) (t.contains("Disc") ? 0 : 1)).get(5));
        }
        InventoryContainer bag = (InventoryContainer) add("Base.Bag_Schoolbag");
        for (String t : new String[] {"Base.Apple", "Base.Apple", "Base.WaterBottle", "Base.Jacket_Leather", "Base.Axe", "Base.Book",
            "Base.Pen", "Base.Nails", "Base.Hammer", "Base.Spoon", "Base.Battery", "Base.Pistol"}) bag.getInventory().AddItem(t);
    }

    /**
     * Ends the loading of the textures asked for so far: the game's own file task decodes each image and setImageData
     * takes its size; only the upload to OpenGL is left out (no context here). Without it nothing of them is queued.
     */
    static void readyTextures() throws Exception {
        var manager = zombie.core.textures.TextureIDAssetManager.instance;
        var succeeded = zombie.asset.AssetManager.class.getDeclaredMethod("onLoadingSucceeded", zombie.asset.Asset.class);
        succeeded.setAccessible(true);
        var data = zombie.core.textures.TextureID.class.getDeclaredField("data");
        data.setAccessible(true);
        var fs = zombie.GameWindow.fileSystem;
        int n = 0;
        for (Object o : new ArrayList<Object>(manager.getAssetTable().values())) {
            var id = (zombie.core.textures.TextureID) o;
            String path = id.getPath() == null ? "" : id.getPath().getPath();
            if (id.isReady()) continue;
            var sub = id.assetParams == null ? null : (zombie.fileSystem.FileSystem.SubTexture)
                SaveProbeBase.get(id.assetParams, "zombie.core.textures.TextureID$TextureIDAssetParams", "subTexture");
            zombie.fileSystem.FileTask task = sub != null
                ? new zombie.asset.FileTask_LoadPackImage(sub.packName, sub.pageName, fs, r -> { })
                : new zombie.asset.FileTask_LoadImageData(path, fs, r -> { });
            zombie.core.textures.ImageData image;
            try {
                image = (zombie.core.textures.ImageData) task.call();
            } catch (Exception e) {
                System.err.println("texture " + path + ": " + e);
                continue;
            }
            id.setImageData(image);
            image.dispose();
            data.set(id, null);
            succeeded.invoke(manager, id);
            n++;
        }
        System.err.println("textures ready: " + n);
    }

    public static void main(String[] args) {
        try {
            run(args);
        } catch (Throwable failure) {
            failure.printStackTrace(System.err);
            System.exit(1);
        }
    }

    static void run(String[] args) throws Exception {
        PrintStream result = System.out;
        System.setOut(System.err);
        zombie.core.Core.soundDisabled = true;
        IsoPlayer player = SavePlayerProbe.load(args);
        zombie.entity.GameEntityManager.Init(IsoWorld.getWorldVersion());
        LuaManager.LoadDirBase("server");
        zombie.ZomboidGlobals.Load();
        // IsoWorld.init, after WorldDictionary.init: the researchable recipes of each item
        ScriptManager.instance.PostWorldDictionaryInit();
        Path save = Path.of(ZomboidFileSystem.instance.getCurrentSaveDir());
        for (String name : new String[] {"map_t.bin", "map_sand.bin", "recorded_media.bin", "erosion.ini", "map_ver.bin"})
            if (Files.exists(Path.of(args[1]).resolve(name)))
                Files.copy(Path.of(args[1]).resolve(name), save.resolve(name), java.nio.file.StandardCopyOption.REPLACE_EXISTING);
        zombie.SandboxOptions.instance.load();
        // what forageSystem.init reads (ForageInitProbe): the script runs it, for the search focus of each item
        LuaSpritesProbe.tiles();
        // GameWindow.enter: the tiles' packs, whose textures are the furniture's icons
        int flags = (zombie.core.textures.TextureID.useCompression ? 4 : 0) | 64;
        for (String p : new String[] {"Tiles2x", "Overlays2x", "JumboTrees2x", "JumboTreesBigs2x"})
            zombie.GameWindow.LoadTexturePack(p, flags);
        zombie.GameWindow.LoadTexturePack("Tiles2x.floor", flags & -5);
        zombie.GameWindow.setTexturePackLookup();
        IsoWorld.instance.metaGrid.CreateStep1();
        IsoWorld.instance.metaGrid.CreateStep2();
        zombie.GameTime.getInstance().init();
        zombie.GameTime.getInstance().load();
        zombie.erosion.ErosionGlobals.Boot(zombie.iso.sprite.IsoSpriteManager.instance);
        zombie.iso.weather.ClimateManager.getInstance().init(IsoWorld.instance.metaGrid);
        zombie.network.GameServer.server = true;
        zombie.iso.IsoPuddles.getInstance();
        zombie.network.GameServer.server = false;
        zombie.radio.ZomboidRadio.getInstance().getRecordedMedia().init();
        PlayerInitProbe.seed(42L);
        inv = player.getInventory();
        changed(player);
        int skipped = 0;
        for (Item script : ScriptManager.instance.getAllItems()) {
            InventoryItem item = null;
            // an animal and a corpse need the world
            if (!script.getFullName().contains("Corpse") && !script.getFullName().contains("Animal"))
                try {
                    item = inv.AddItem(script.getFullName());
                } catch (Exception e) {
                    System.err.println("AddItem " + script.getFullName() + ": " + e);
                }
            if (item == null) skipped++;
        }
        System.err.println("item types skipped: " + skipped);

        ByteBuffer bytes = ByteBuffer.allocate(1 << 25);
        player.save(bytes);
        bytes.flip();
        byte[] data = new byte[bytes.remaining()];
        bytes.get(data);
        Path db = save.resolve("players.db");
        try (var connection = java.sql.DriverManager.getConnection("jdbc:sqlite:" + db);
             var update = connection.prepareStatement("UPDATE localPlayers SET data=?, worldversion=? WHERE id=1")) {
            update.setBytes(1, data);
            update.setInt(2, IsoWorld.getWorldVersion());
            if (update.executeUpdate() != 1) throw new IllegalStateException("players.db not updated");
        }
        zombie.GameTime.getInstance().load();
        player = new IsoPlayer(IsoCell.getInstance());
        IsoPlayer.setInstance(player);
        IsoPlayer.players[0] = player;
        PlayerInitProbe.seed(1L);
        player.load(ByteBuffer.wrap(data), IsoWorld.getWorldVersion());

        var loader = zombie.gameStates.GameLoadingState.class.getDeclaredField("loader");
        loader.setAccessible(true);
        loader.set(null, Thread.currentThread());
        StringBuilder out = new StringBuilder();
        LuaManager.env.rawset("emit", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
            out.append(frame.get(0)).append('\n');
            return 0;
        });
        var queued = SpriteRenderer.instance.states.getPopulating();
        queued.numSprites = 0;
        LuaManager.env.rawset("drawn", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
            StringBuilder sb = new StringBuilder();
            try {
                MenuDrawProbe.dump(sb, "main", queued);
            } catch (Exception e) {
                throw new RuntimeException(e);
            }
            // a font page is named after its file: the port writes the path with '/' on every system
            sb = new StringBuilder(sb.toString().replace('\\', '/'));
            int count = queued.numSprites;
            queued.numSprites = 0;
            frame.push(frame.get(0) == Boolean.TRUE ? sb.toString() : count + " " + sb.toString().hashCode());
            return 1;
        });
        LuaManager.env.rawset("ready", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
            try {
                readyTextures();
            } catch (Exception e) {
                throw new RuntimeException(e);
            }
            return 0;
        });
        LuaManager.env.rawset("train", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
            IsoPlayer p = (IsoPlayer) frame.get(0);
            for (var perk : zombie.characters.skills.PerkFactory.PerkList) p.setPerkLevelDebug(perk, 7);
            p.getKnownRecipes().add("Nutritionist");
            return 0;
        });
        var script = LuaCompiler.loadstring(Files.readString(Path.of(args[2])), "itemtooltip", LuaManager.env);
        Object[] r = LuaManager.caller.pcall(LuaManager.thread, script);
        if (r[0] != Boolean.TRUE) out.append("ERROR ").append(r[1]).append('\n');
        result.print(out);
        result.flush();
        Runtime.getRuntime().halt(0);
    }
}
