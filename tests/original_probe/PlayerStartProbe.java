import java.util.List;
import java.util.Random;
import zombie.core.random.RandAbstract;
import zombie.core.random.RandLua;
import zombie.core.random.RandStandard;
import zombie.Lua.LuaEventManager;
import zombie.inventory.InventoryItem;
import zombie.inventory.ItemContainer;
import zombie.inventory.types.InventoryContainer;
import zombie.inventory.types.Literature;
import zombie.characters.IsoPlayer;
import zombie.characters.SurvivorDesc;
import zombie.characters.professions.CharacterProfessionDefinition;
import zombie.characters.skills.PerkFactory;
import zombie.network.GameServer;
import zombie.scripting.objects.CharacterProfession;
import zombie.scripting.objects.CharacterTrait;

// The XP side of a new character: IsoWorld hands the descriptor (profession boosts, SurvivorDesc.setProfessionSkills)
// and the Lua traits to IsoGameCharacter.applyTraits. Each scenario prints, for every perk the character ends up
// with, `id level xp boost`, perks in PerkFactory.PerkList order.
public final class PlayerStartProbe {
    static void scenario(java.io.PrintStream out, String name, CharacterProfession profession, List<CharacterTrait> traits) {
        var player = new IsoPlayer(zombie.iso.IsoWorld.instance.currentCell, new SurvivorDesc(), 8280, 11670, 0);
        GameServer.server = false;
        player.setCurrent(null);
        var desc = player.getDescriptor();
        desc.setProfessionSkills(CharacterProfessionDefinition.getCharacterProfessionDefinition(profession));
        player.applyTraits(traits);
        out.println("scenario " + name);
        var boosts = desc.getXPBoostMap();
        for (var perk : PerkFactory.PerkList) {
            int level = player.getPerkLevel(perk);
            Integer boost = boosts.get(perk);
            if (level > 0 || boost != null) {
                out.println(perk.getId() + " " + level + " " + (int) player.getXp().getXP(perk) + " " + (boost == null ? "-" : boost));
            }
        }
    }

    static void seed(RandAbstract r, long seed) throws Exception {
        var rf = RandAbstract.class.getDeclaredField("rand");
        rf.setAccessible(true);
        rf.set(r, new Random(seed));
        var idf = RandAbstract.class.getDeclaredField("id");
        idf.setAccessible(true);
        idf.set(r, 0);
    }

    static void items(java.io.PrintStream out, ItemContainer c, String indent) {
        for (InventoryItem it : c.getItems()) {
            String extra = "";
            if (it instanceof Literature l) extra += " lockedBy=" + l.getLockedBy();
            if (it.getKeyId() != -1) extra += " keyId=" + it.getKeyId();
            out.println(indent + it.getFullType() + " | " + it.getName() + " | id=" + it.getID() + extra);
            if (it instanceof InventoryContainer ic) items(out, ic.getInventory(), indent + "  ");
        }
    }

    // SpawnItems.OnNewGame (media/lua/shared/Items/SpawnItems.lua) through the OnNewGame event of the original Lua.
    static void start(java.io.PrintStream out, String name, CharacterProfession profession, List<CharacterTrait> traits, int x, int y, long seed) throws Exception {
        var desc = new SurvivorDesc();
        desc.setForename("Ana");
        desc.setSurname("Silva");
        desc.setCharacterProfession(profession);
        var player = new IsoPlayer(zombie.iso.IsoWorld.instance.currentCell, desc, x, y, 0);
        GameServer.server = false;
        player.setCurrent(null);
        player.applyTraits(traits);
        seed(RandStandard.INSTANCE, seed);
        seed(RandLua.INSTANCE, seed + 1);
        var room = zombie.iso.IsoWorld.instance.metaGrid.getRoomAt(x, y, 0);
        // the building keys are drawn when the meta grid is made and differ from run to run: pin this one
        if (room != null && room.getBuilding() != null) room.getBuilding().setKeyId(4242);
        out.println("start " + name + " room=" + (room != null && room.getBuilding() != null ? room.getBuilding().getKeyId() : -1));
        LuaEventManager.triggerEvent("OnNewGame", player, null);
        items(out, player.getInventory(), "");
        out.println("next " + RandStandard.INSTANCE.Next(1000000) + " " + RandLua.INSTANCE.Next(1000000));
    }

    public static void main(String[] args) throws Exception {
        ServerHarness.run(args[0], out -> {
            var cell = zombie.iso.IsoWorld.instance.currentCell;
            BodyProbe.load(cell);
            scenario(out, "unemployed", CharacterProfession.UNEMPLOYED, List.of());
            scenario(out, "carpenter", CharacterProfession.CARPENTER, List.of(CharacterTrait.HANDY, CharacterTrait.WEAK, CharacterTrait.COOK));
            scenario(out, "doctor", CharacterProfession.DOCTOR, List.of(CharacterTrait.FIT, CharacterTrait.STRONG));
            for (long seed = 1; seed <= 400; seed++) {
                start(out, "doctor-" + seed, CharacterProfession.DOCTOR, List.of(CharacterTrait.SPEED_DEMON, CharacterTrait.COOK), 8280, 11670, seed);
                start(out, "ranger-" + seed, CharacterProfession.PARK_RANGER, List.of(CharacterTrait.HIKER, CharacterTrait.HUNTER), 8200, 11600, seed + 100);
            }
        });
    }
}
