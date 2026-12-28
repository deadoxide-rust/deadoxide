import java.io.PrintStream;
import java.lang.reflect.Field;
import java.util.ArrayList;
import java.util.Collections;
import fmod.fmod.FMODManager;
import zombie.audio.parameters.ParameterFootstepMaterial;
import zombie.audio.parameters.ParameterFootstepMaterial2;
import zombie.characters.IsoPlayer;
import zombie.characters.SurvivorDesc;
import zombie.core.Core;
import zombie.iso.IsoCamera;
import zombie.iso.IsoCell;
import zombie.iso.IsoGridSquare;
import zombie.iso.IsoObject;
import zombie.iso.IsoPuddles;
import zombie.iso.IsoWorld;
import zombie.iso.objects.IsoBrokenGlass;
import zombie.iso.sprite.IsoSprite;
import zombie.iso.sprite.IsoSpriteManager;
import zombie.iso.SpriteDetails.IsoObjectType;
import zombie.network.GameServer;

/**
 * The ORIGINAL ParameterFootstepMaterial / ParameterFootstepMaterial2 (calculateCurrentValue) of a player standing on
 * crafted squares, over the booted server's tile definitions. Pairs with `pz-dump footstep`.
 *   SPRITE <name> <material> <material2>: one square holding only that sprite, for every sprite whose properties
 *     have FootstepMaterial, every stairs sprite and every sprite of the trash/leaves tilesets (sorted by name).
 *   CASE <n> <material> <material2>: the crafted combinations of `cases` below.
 * Puddles: GameServer.server is cleared while the parameters run and the square's puddle cache is primed, so
 * getPuddlesInGround answers the value the case sets (the climate's own puddles are not part of this case).
 */
public final class FootstepProbe {
    static IsoCell cell;
    static IsoPlayer player;
    static IsoPlayer other;
    static int n;

    static void setField(Object o, Class<?> c, String name, Object v) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        f.set(o, v);
    }

    static IsoGridSquare square(float puddles) throws Exception {
        IsoGridSquare sq = new IsoGridSquare(cell, null, 4000, 4000, 0);
        float size = IsoPuddles.getInstance().getPuddlesSize() + Core.getInstance().getPerfPuddles() + IsoCamera.frameState.offscreenWidth;
        setField(sq, IsoGridSquare.class, "puddlesCacheSize", size);
        setField(sq, IsoGridSquare.class, "puddlesCacheLevel", puddles);
        return sq;
    }

    static IsoObject object(IsoGridSquare sq, String sprite) {
        IsoObject o = new IsoObject(cell, sq, IsoSpriteManager.instance.namedMap.get(sprite));
        sq.getObjects().add(o);
        return o;
    }

    static String materials(IsoGridSquare sq) {
        player.setCurrent(sq);
        boolean server = GameServer.server;
        GameServer.server = false;
        int m = (int) new ParameterFootstepMaterial(player).calculateCurrentValue();
        int m2 = (int) new ParameterFootstepMaterial2(player).calculateCurrentValue();
        GameServer.server = server;
        return m + " " + m2;
    }

    static boolean listed(IsoSprite s) {
        IsoObjectType t = s.getTileType();
        boolean stairs = t == IsoObjectType.stairsTN || t == IsoObjectType.stairsMN || t == IsoObjectType.stairsBN
            || t == IsoObjectType.stairsTW || t == IsoObjectType.stairsMW || t == IsoObjectType.stairsBW;
        String ts = s.tilesetName;
        boolean set = "d_trash_1".equals(ts) || "trash_01".equals(ts) || "d_floorleaves_1".equals(ts);
        return stairs || set || (s.getProperties() != null && s.getProperties().has("FootstepMaterial"));
    }

    static void caseLine(PrintStream out, IsoGridSquare sq) {
        out.println("CASE " + n++ + " " + materials(sq));
    }

    /** Sprite names used by the cases (all in the vanilla tile definitions). */
    static final String CARPET = "floors_interior_carpet_01_0";
    static final String STAIRS = "fixtures_stairs_01_0";
    static final String GRASS = "blends_natural_01_16";
    static final String WALL = "walls_exterior_house_01_0";
    static final String TRASH = "trash_01_0";
    static final String LEAVES = "d_floorleaves_1_0";

    static void cases(PrintStream out) throws Exception {
        // 0: no square at all
        player.setCurrent(null);
        out.println("CASE " + n++ + " " + materials(null));
        // 1: an empty square
        caseLine(out, square(0f));
        // 2: a wall only (no FootstepMaterial) -> Concrete
        IsoGridSquare sq = square(0f);
        object(sq, WALL);
        caseLine(out, sq);
        // 3: stairs only
        sq = square(0f);
        object(sq, STAIRS);
        caseLine(out, sq);
        // 4: carpet then grass: the last object with the property wins
        sq = square(0f);
        object(sq, CARPET);
        object(sq, GRASS);
        caseLine(out, sq);
        // 5: grass then carpet
        sq = square(0f);
        object(sq, GRASS);
        object(sq, CARPET);
        caseLine(out, sq);
        // 6: carpet and stairs (the property beats the staircase)
        sq = square(0f);
        object(sq, CARPET);
        object(sq, STAIRS);
        caseLine(out, sq);
        // 7: an object without a sprite
        sq = square(0f);
        sq.getObjects().add(new IsoObject(cell));
        caseLine(out, sq);
        // 8-9: broken glass (a special object) on carpet, then trash before leaves
        sq = square(0f);
        object(sq, CARPET);
        IsoBrokenGlass glass = new IsoBrokenGlass(cell);
        glass.setSprite(IsoSpriteManager.instance.namedMap.get("brokenglass_1_0"));
        sq.getObjects().add(glass);
        sq.getSpecialObjects().add(glass);
        caseLine(out, sq);
        sq = square(0f);
        object(sq, CARPET);
        object(sq, TRASH);
        object(sq, LEAVES);
        caseLine(out, sq);
        // 10: leaves before trash
        sq = square(0f);
        object(sq, LEAVES);
        object(sq, TRASH);
        caseLine(out, sq);
        // 11-16: puddle levels across the 0.1 and 0.5 thresholds
        for (float p : new float[] {-1f, 0.1f, 0.10001f, 0.5f, 0.50001f, 1f}) {
            sq = square(p);
            object(sq, GRASS);
            caseLine(out, sq);
        }
        // 17-22: one listener, a second player below, level with or above the character (Upstairs)
        int listeners = FMODManager.instance.getNumListeners();
        setField(FMODManager.instance, FMODManager.class, "numListeners", 1);
        int numPlayers = IsoPlayer.numPlayers;
        IsoPlayer.numPlayers = 2;
        IsoPlayer.players[0] = player;
        IsoPlayer.players[1] = other;
        float[][] zs = {{1f, 0f}, {1f, 0.99f}, {1f, 1f}, {0f, 1f}, {0.5f, -0.5f}, {2.5f, 1.75f}};
        for (float[] z : zs) {
            player.setZ(z[0]);
            other.setZ(z[1]);
            sq = square(0f);
            object(sq, CARPET);
            caseLine(out, sq);
        }
        // 23: two listeners: the Upstairs test is skipped
        setField(FMODManager.instance, FMODManager.class, "numListeners", 2);
        player.setZ(1f);
        other.setZ(0f);
        sq = square(0f);
        object(sq, CARPET);
        caseLine(out, sq);
        // 24: one listener, the first other slot is empty (null is skipped, the next player decides)
        setField(FMODManager.instance, FMODManager.class, "numListeners", 1);
        IsoPlayer.numPlayers = 3;
        IsoPlayer.players[1] = null;
        IsoPlayer.players[2] = other;
        caseLine(out, sq);
        setField(FMODManager.instance, FMODManager.class, "numListeners", listeners);
        IsoPlayer.numPlayers = numPlayers;
        IsoPlayer.players[1] = null;
        IsoPlayer.players[2] = null;
        player.setZ(0f);
    }

    public static void main(String[] args) throws Exception {
        ServerHarness.run(args[0], out -> {
            cell = IsoWorld.instance.currentCell;
            player = new IsoPlayer(cell, new SurvivorDesc(), 4000, 4000, 0);
            other = new IsoPlayer(cell, new SurvivorDesc(), 4001, 4000, 0);
            IsoPlayer.players[0] = null;
            out.println("LISTENERS " + FMODManager.instance.getNumListeners() + " " + IsoPlayer.numPlayers);
            ArrayList<String> names = new ArrayList<>();
            for (IsoSprite s : IsoSpriteManager.instance.namedMap.values()) {
                if (s.name != null && listed(s)) names.add(s.name);
            }
            Collections.sort(names);
            for (String name : names) {
                IsoGridSquare sq = square(0f);
                object(sq, name);
                out.println("SPRITE " + name + " " + materials(sq));
            }
            cases(out);
        });
    }
}
