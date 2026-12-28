import java.io.PrintStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HexFormat;
import java.util.TreeMap;
import zombie.ZomboidFileSystem;
import zombie.characters.IsoPlayer;
import zombie.core.Core;
import zombie.core.ImmutableColor;
import zombie.core.skinnedmodel.visual.ItemVisual;
import zombie.core.skinnedmodel.visual.ItemVisuals;
import zombie.inventory.InventoryItem;
import zombie.inventory.ItemContainer;
import zombie.inventory.types.InventoryContainer;
import zombie.iso.IsoCell;
import zombie.scripting.objects.Registries;
import zombie.world.WorldDictionary;

/** Loads row 1 with the original IsoPlayer.load; all game writes go to scratch. */
public final class SavePlayerProbe extends SaveProbeBase {
    static String value(Object field) {
        if (field instanceof byte[] bytes) return HexFormat.of().formatHex(bytes);
        if (field instanceof Float f) return Integer.toHexString(Float.floatToRawIntBits(f));
        if (field instanceof ImmutableColor c)
            return String.format("%02x%02x%02x", c.getRedByte(), c.getGreenByte(), c.getBlueByte());
        return String.valueOf(field);
    }

    static String fields(Object o, String... names) throws Exception {
        StringBuilder line = new StringBuilder();
        for (String name : names)
            line.append('\t').append(value(get(o, o.getClass().getName(), name)));
        return line.toString();
    }

    static void visual(String prefix, ItemVisual visual) throws Exception {
        if (visual == null) { log(prefix + "\tnull"); return; }
        log(prefix + fields(visual, "fullType", "clothingItemName", "alternateModelName", "tint",
            "baseTexture", "textureChoice", "hue", "decal", "blood", "dirt", "holes",
            "basicPatches", "denimPatches", "leatherPatches"));
    }

    static void inventory(String path, ItemContainer container) {
        log("count\t" + path + "\t" + container.getItems().size());
        for (int i = 0; i < container.getItems().size(); i++) {
            var item = container.getItems().get(i);
            String index = path + "." + i;
            log("item\t" + index + "\t" + item.getFullType() + "\t" + item.getID());
            if (item instanceof InventoryContainer bag) inventory(index, bag.getInventory());
        }
    }

    static void dump(IsoPlayer player) throws Exception {
        var desc = player.getDescriptor();
        log("desc\t" + desc.getID() + "\t" + desc.getForename() + "\t" + desc.getSurname() + "\t"
            + desc.getTorso() + "\t" + player.isFemale() + "\t" + Registries.CHARACTER_PROFESSION.getLocation(desc.getCharacterProfession())
            + "\t" + desc.getVoicePrefix() + "\t" + value(desc.getVoicePitch()) + "\t" + desc.getVoiceType());
        log("stats" + fields(desc, "bravery", "aggressiveness", "compassion", "loner", "temper",
            "friendliness", "favourindoors", "loyalty"));
        for (String extra : desc.getExtras()) log("extra\t" + extra);
        var boosts = new TreeMap<String, Integer>();
        desc.getXPBoostMap().forEach((perk, level) -> boosts.put(perk.getId(), level));
        boosts.forEach((perk, level) -> log("boost\t" + perk + "\t" + level));
        var human = player.getHumanVisual();
        log("human" + fields(human, "skinColor", "skinTexture", "skinTextureName", "bodyHair", "zombieRotStage",
            "hairModel", "beardModel", "hairColor", "beardColor", "naturalHairColor", "naturalBeardColor",
            "nonAttachedHair", "blood", "dirt", "holes"));
        log("body\t" + human.getBodyVisuals().size());
        for (var v : human.getBodyVisuals()) visual("bodyVisual", v);
        var worn = player.getWornItems();
        log("worn\t" + worn.size());
        for (int i = 0; i < worn.size(); i++) {
            InventoryItem item = worn.getItemByIndex(i);
            log("wear\t" + worn.getLocation(item) + "\t" + item.getFullType() + "\t" + item.getID());
        }
        ItemVisuals visuals = new ItemVisuals();
        worn.getItemVisuals(visuals);
        log("skin\t" + human.getSkinTexture());
        log("visuals\t" + visuals.size());
        for (var visual : visuals) visual("itemVisual", visual);
        inventory("root", player.getInventory());
    }

    public static void main(String[] args) {
        try {
            runProbe(args);
        } catch (Throwable failure) {
            failure.printStackTrace(System.err);
            System.exit(1);
        }
    }

    static void runProbe(String[] args) throws Exception {
        PrintStream result = System.out;
        System.setOut(System.err);
        dump(load(args));
        result.print(out);
        result.flush();
        System.exit(0);
    }

    /** Boots the client's Lua and loads player 1 of the save in args[1], copied into the scratch cache args[0]. */
    static IsoPlayer load(String[] args) throws Exception {
        game = SavePlayerProbe.class.getClassLoader();
        LuaGameProbe.init(new String[] {args[0], "shared", "client"});
        zombie.core.skinnedmodel.population.PopTemplateManager.instance.init();
        LuaBootProbe.fire("OnGameBoot");
        // LuaGameProbe enqueues textures and clothing on the same queue. A headless
        // client has no renderer to release image buffers, so pump only XML tasks.
        var files = zombie.GameWindow.fileSystem;
        var outfits = zombie.core.skinnedmodel.population.OutfitManager.instance;
        var added = (java.util.List<?>)get(files, "zombie.fileSystem.FileSystemImpl", "added");
        for (var entry : added) {
            String type = entry.getClass().getName();
            if (!(get(entry, type, "task") instanceof zombie.asset.FileTask_ParseXML)) {
                files.cancelAsync((int)get(entry, type, "id"));
            }
        }
        long deadline = System.nanoTime() + 60_000_000_000L;
        while (outfits.isLoadingClothingItems()) {
            if (System.nanoTime() > deadline) throw new IllegalStateException("clothing assets still loading");
            files.updateAsyncTransactions();
            Thread.sleep(2);
        }
        Core.getInstance().setGameMode("Sandbox");
        Core.gameSaveWorld("saved-player");
        Path dest = Path.of(ZomboidFileSystem.instance.getCurrentSaveDir());
        Files.createDirectories(dest);
        Path backup = Path.of(args[1]);
        for (String name : new String[]{"players.db", "WorldDictionary.bin", "players.db-journal", "players.db-wal"}) {
            if (Files.exists(backup.resolve(name))) Files.copy(backup.resolve(name), dest.resolve(name));
        }
        WorldDictionary.setIsNewGame(false);
        WorldDictionary.init();
        new IsoCell(1, 1);
        org.sqlite.SQLiteConfig config = new org.sqlite.SQLiteConfig();
        config.setReadOnly(true);
        try (var db = config.createConnection("jdbc:sqlite:" + dest.resolve("players.db"));
             var query = db.prepareStatement("SELECT data,worldversion,isDead FROM localPlayers WHERE id=1");
             var row = query.executeQuery()) {
            if (!row.next()) throw new IllegalStateException("missing local player 1");
            var player = new IsoPlayer(IsoCell.getInstance());
            IsoPlayer.setInstance(player);
            IsoPlayer.players[0] = player;
            var data = java.nio.ByteBuffer.wrap(row.getBytes(1));
            PlayerInitProbe.seed(1L);
            player.load(data, row.getInt(2));
            if (data.hasRemaining()) throw new IllegalStateException("unread player bytes: " + data.remaining());
            if (row.getBoolean(3)) {
                player.getBodyDamage().setOverallBodyHealth(0);
                player.setHealth(0);
            }
            return player;
        }
    }
}
