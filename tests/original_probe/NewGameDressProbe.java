import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HexFormat;
import java.util.List;
import java.util.Random;
import zombie.Lua.LuaEventManager;
import zombie.characters.IsoPlayer;
import zombie.characters.SurvivorDesc;
import zombie.core.random.RandAbstract;
import zombie.core.random.RandLua;
import zombie.core.random.RandStandard;
import zombie.inventory.InventoryItem;
import zombie.inventory.InventoryItemFactory;
import zombie.network.GameServer;
import zombie.scripting.objects.CharacterProfession;
import zombie.scripting.objects.CharacterTrait;

// A new character's inventory as the original saves it: the menu's descriptor holds worn clothing items, the IsoPlayer
// constructor runs IsoGameCharacter.Dressup (WornItems.setFromItemVisuals + addItemsToItemContainer), and the OnNewGame
// event (SpawnItems.lua) adds the starting items. For each seed the probe prints what IsoPlayer.save writes of it:
// ItemContainer.save's bytes, the saved index of every worn item and of each hand, and the inventory index of the
// hands (IsoGameCharacter.save). The descriptor's worn visuals are written to <scratch>/worn-<seed>.txt for the port to
// dress the same descriptor (the menu draws them with the game's unseeded generator).
public final class NewGameDressProbe {
    // the default outfit the menu dresses a new character in (CharacterCreationMain.dressWithDefinitions)
    static final String[] OUTFIT = {
        "Base.Belt2", "Base.Tshirt_DefaultTEXTURE_TINT", "Base.Trousers_DefaultTEXTURE_TINT", "Base.Socks_Ankle", "Base.Shoes_TrainerTINT"
    };

    static void seed(RandAbstract r, long seed) throws Exception {
        var rf = RandAbstract.class.getDeclaredField("rand");
        rf.setAccessible(true);
        rf.set(r, new Random(seed));
        var idf = RandAbstract.class.getDeclaredField("id");
        idf.setAccessible(true);
        idf.set(r, 0);
    }

    static String location(zombie.scripting.objects.ItemBodyLocation l) {
        return zombie.scripting.objects.Registries.ITEM_BODY_LOCATION.getLocation(l).toString();
    }

    static void scenario(java.io.PrintStream out, Path scratch, long seed, boolean female, CharacterProfession profession,
                         List<CharacterTrait> traits, String[] outfit) throws Exception {
        var desc = new SurvivorDesc();
        desc.setForename("Ana");
        desc.setSurname("Silva");
        desc.setCharacterProfession(profession);
        desc.setFemale(female);
        // the menu's descriptor: its worn items, made by instanceItem before the world exists
        // the menu draws these visuals with the game's unseeded generators; seed them here so each run (and the golden
        // hash) is reproducible; the port reads the drawn visuals from worn-<seed>.txt either way
        zombie.core.skinnedmodel.population.OutfitRNG.setSeed(seed);
        seed(RandStandard.INSTANCE, seed + 2);
        seed(RandLua.INSTANCE, seed + 3);
        var menu = new SurvivorDesc();
        menu.setFemale(female);
        var lines = new ArrayList<String>();
        for (String type : outfit) {
            InventoryItem item = InventoryItemFactory.CreateItem(type);
            if (item == null) throw new AssertionError(type);
            menu.setWornItem(item.getBodyLocation(), item);
        }
        for (int i = 0; i < menu.getWornItems().size(); i++) {
            var worn = menu.getWornItems().get(i);
            var visual = worn.getItem().getVisual();
            ByteBuffer bb = ByteBuffer.allocate(4096);
            visual.save(bb);
            lines.add(location(worn.getLocation()) + "|" + worn.getItem().getFullType() + "|"
                + HexFormat.of().formatHex(java.util.Arrays.copyOf(bb.array(), bb.position())));
        }
        Files.write(scratch.resolve("worn-" + seed + ".txt"), lines);
        var x = 8280;
        var y = 11670;
        var player = new IsoPlayer(zombie.iso.IsoWorld.instance.currentCell, desc, x, y, 0);
        GameServer.server = false;
        player.setCurrent(null);
        player.applyTraits(traits);
        zombie.core.skinnedmodel.population.OutfitRNG.setSeed(0);
        seed(RandStandard.INSTANCE, seed);
        seed(RandLua.INSTANCE, seed + 1);
        // IsoPlayer(cell, desc, ...) runs this on its own descriptor: WornItems.setFromItemVisuals + addItemsToItemContainer
        player.Dressup(menu);
        var room = zombie.iso.IsoWorld.instance.metaGrid.getRoomAt(x, y, 0);
        if (room != null && room.getBuilding() != null) room.getBuilding().setKeyId(4242);
        LuaEventManager.triggerEvent("OnNewGame", player, null);
        ByteBuffer buffer = ByteBuffer.allocate(1 << 20);
        var inventory = player.getInventory();
        ArrayList<InventoryItem> saved = inventory.save(buffer, player);
        byte[] bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        out.println("dress " + seed + " female=" + female + " worn=" + player.getWornItems().size() + " items=" + inventory.getItems().size()
            + " saved=" + saved.size());
        out.println("container " + bytes.length + " " + HexFormat.of().formatHex(bytes));
        StringBuilder worn = new StringBuilder("worn");
        for (int i = 0; i < player.getWornItems().size(); i++) {
            var w = player.getWornItems().get(i);
            worn.append(' ').append(location(w.getLocation())).append('=').append(saved.indexOf(w.getItem()));
        }
        out.println(worn);
        out.println("hands " + saved.indexOf(player.getPrimaryHandItem()) + " " + saved.indexOf(player.getSecondaryHandItem()) + " "
            + inventory.getItems().indexOf(player.getPrimaryHandItem()) + " " + inventory.getItems().indexOf(player.getSecondaryHandItem()));
        out.println("next " + RandStandard.INSTANCE.Next(1000000) + " " + RandLua.INSTANCE.Next(1000000));
    }

    // the default outfit, with a hat on every fourth character and reading glasses on every fifth
    static String[] outfit(long seed) {
        var list = new ArrayList<>(java.util.Arrays.asList(OUTFIT));
        if (seed % 4 == 0) list.add("Base.Hat_BaseballCapTINT");
        if (seed % 5 == 0) list.add("Base.Glasses_Reading");
        return list.toArray(new String[0]);
    }

    public static void main(String[] args) throws Exception {
        Path scratch = Path.of(args[0]).toAbsolutePath();
        ServerHarness.run(args[0], out -> {
            var cell = zombie.iso.IsoWorld.instance.currentCell;
            BodyProbe.load(cell);
            for (long seed = 1; seed <= 40; seed++) {
                scenario(out, scratch, seed, seed % 2 == 0, seed % 3 == 0 ? CharacterProfession.DOCTOR : CharacterProfession.UNEMPLOYED,
                    seed % 3 == 0 ? List.of(CharacterTrait.SPEED_DEMON, CharacterTrait.COOK) : List.of(CharacterTrait.SLOW_READER), outfit(seed));
            }
        });
    }
}
