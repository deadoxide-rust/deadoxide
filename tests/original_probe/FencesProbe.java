import java.io.PrintStream;
import java.lang.reflect.Field;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Random;
import zombie.SandboxOptions;
import zombie.characters.IsoPlayer;
import zombie.characters.IsoZombie;
import zombie.core.properties.PropertyContainer;
import zombie.core.random.RandAbstract;
import zombie.core.random.RandStandard;
import zombie.core.skinnedmodel.population.OutfitRNG;
import zombie.iso.BentFences;
import zombie.iso.BrokenFences;
import zombie.iso.IsoCell;
import zombie.iso.IsoChunk;
import zombie.iso.IsoChunkMap;
import zombie.iso.IsoDirections;
import zombie.iso.IsoGridSquare;
import zombie.iso.IsoObject;
import zombie.iso.IsoWorld;
import zombie.iso.objects.IsoThumpable;
import zombie.iso.objects.IsoWorldInventoryObject;
import zombie.iso.sprite.IsoSprite;
import zombie.iso.sprite.IsoSpriteManager;
import zombie.network.GameServer;

// Differential probe for zombie.iso.BrokenFences and zombie.iso.BentFences on a clean 16x16 z=0 sandbox grid.
public class FencesProbe {
    static final int BLOCK_X = 1000;
    static final int BLOCK_Y = 1000;
    static final int OX = BLOCK_X * 8;
    static final int OY = BLOCK_Y * 8;
    static final String FLOOR_TILE = "floors_exterior_natural_01_24";

    static void resetRand(long seed) throws Exception {
        Field rf = RandAbstract.class.getDeclaredField("rand");
        rf.setAccessible(true);
        rf.set(RandStandard.INSTANCE, new Random(seed));
        Field idf = RandAbstract.class.getDeclaredField("id");
        idf.setAccessible(true);
        idf.set(RandStandard.INSTANCE, 0);
        OutfitRNG.setSeed(seed);
    }

    static int draws() throws Exception {
        return (Integer) ActionContextProbe.g(RandStandard.INSTANCE, "id");
    }

    static void setupSandboxGrid(IsoCell cell) throws Exception {
        IsoPlayer.numPlayers = 1;
        IsoChunkMap cm = cell.getChunkMap(0);
        if (cm == null) {
            cm = new IsoChunkMap(cell);
            cell.chunkMap[0] = cm;
        }
        cm.playerId = 0;
        cm.ignore = false;
        cm.setInitialPos(BLOCK_X, BLOCK_Y);
        for (int wx = BLOCK_X; wx <= BLOCK_X + 1; wx++) {
            for (int wy = BLOCK_Y; wy <= BLOCK_Y + 1; wy++) {
                IsoChunk ch = new IsoChunk(cell);
                ch.wx = wx;
                ch.wy = wy;
                ch.assignLoadID();
                ch.setMinMaxLevel(0, 0);
                for (int ly = 0; ly < 8; ly++) {
                    for (int lx = 0; lx < 8; lx++) {
                        int x = wx * 8 + lx;
                        int y = wy * 8 + ly;
                        IsoGridSquare sq = IsoGridSquare.getNew(cell, null, x, y, 0);
                        for (int i = 0; i < 4; i++) {
                            if (sq.lighting[i] == null) sq.lighting[i] = new IsoGridSquare.Lighting();
                        }
                        ch.setSquare(lx, ly, 0, sq);
                    }
                }
                ch.refs.add(cm);
                if (!cm.setChunkDirect(ch, false)) {
                    throw new IllegalStateException("setChunkDirect failed for " + wx + "," + wy);
                }
            }
        }
    }

    static void clearGrid(IsoCell cell, boolean withFloor) {
        for (int y = OY; y < OY + 16; y++) {
            for (int x = OX; x < OX + 16; x++) {
                IsoGridSquare sq = cell.getGridSquare(x, y, 0);
                sq.getObjects().clear();
                sq.getSpecialObjects().clear();
                sq.getWorldObjects().clear();
                sq.getMovingObjects().clear();
                sq.propertiesDirty = true;
                if (withFloor) {
                    IsoObject floor = IsoObject.getNew(sq, FLOOR_TILE, null, false);
                    sq.getObjects().add(floor);
                }
            }
        }
        recalcGrid(cell);
    }

    static void recalcGrid(IsoCell cell) {
        for (int y = OY; y < OY + 16; y++) {
            for (int x = OX; x < OX + 16; x++) {
                cell.getGridSquare(x, y, 0).RecalcProperties();
            }
        }
        for (int y = OY; y < OY + 16; y++) {
            for (int x = OX; x < OX + 16; x++) {
                cell.getGridSquare(x, y, 0).RecalcAllWithNeighbours(true);
            }
        }
    }

    static IsoObject putTile(IsoCell cell, int lx, int ly, String spriteName) {
        IsoGridSquare sq = cell.getGridSquare(OX + lx, OY + ly, 0);
        IsoObject obj = IsoObject.getNew(sq, spriteName, null, false);
        sq.getObjects().add(obj);
        return obj;
    }

    static IsoThumpable putThumpable(IsoCell cell, int lx, int ly, String spriteName, boolean north) {
        IsoGridSquare sq = cell.getGridSquare(OX + lx, OY + ly, 0);
        IsoThumpable th = new IsoThumpable(cell, sq, spriteName, north, null);
        sq.getObjects().add(th);
        return th;
    }

    static void dumpGrid(PrintStream out, IsoCell cell, String tag, int x0, int y0, int x1, int y1) throws Exception {
        out.printf("STATE %s draws=%d%n", tag, draws());
        for (int ly = y0; ly <= y1; ly++) {
            for (int lx = x0; lx <= x1; lx++) {
                IsoGridSquare sq = cell.getGridSquare(OX + lx, OY + ly, 0);
                StringBuilder objs = new StringBuilder();
                for (int i = 0; i < sq.getObjects().size(); i++) {
                    IsoObject o = sq.getObjects().get(i);
                    if (i > 0) objs.append(';');
                    if (o instanceof IsoWorldInventoryObject wio) {
                        var item = wio.getItem();
                        objs.append("WIO(")
                            .append(item.getFullType()).append(',')
                            .append(item.getID()).append(',')
                            .append(Float.floatToRawIntBits(wio.xoff)).append(',')
                            .append(Float.floatToRawIntBits(wio.yoff)).append(',')
                            .append(Float.floatToRawIntBits(item.worldZRotation)).append(')');
                    } else {
                        String cls = o.getClass().getSimpleName();
                        String sn = o.sprite != null ? o.sprite.name : "null";
                        objs.append(cls).append('(').append(sn).append(",d=").append(o.getDamage()).append(')');
                    }
                }
                int cm = (Integer) ActionContextProbe.g(sq, "collideMatrix");
                int pm = (Integer) ActionContextProbe.g(sq, "pathMatrix");
                int vm = (Integer) ActionContextProbe.g(sq, "visionMatrix");
                out.printf("SQ %d,%d cm=%08x pm=%08x vm=%08x objs=[%s]%n", lx, ly, cm, pm, vm, objs);
            }
        }
    }

    static String findFirstSpriteWithMaterial(String mat) {
        ArrayList<String> names = new ArrayList<>(IsoSpriteManager.instance.namedMap.keySet());
        Collections.sort(names);
        for (String name : names) {
            IsoSprite sp = IsoSpriteManager.instance.namedMap.get(name);
            if (sp == null) continue;
            PropertyContainer p = sp.getProperties();
            if (p == null) continue;
            if (mat.equals(p.get("Material")) || mat.equals(p.get("Material2")) || mat.equals(p.get("Material3"))) {
                return name;
            }
        }
        return null;
    }

    static void dumpThumpData(PrintStream out, String tag, BentFences.ThumpData td) {
        Object dirTo = null, dirBent = null;
        int total = 0, stage = 0, health = 0, stages = 0, req = 0;
        float mult = 0;
        try {
            total = (Integer) ActionContextProbe.g(td, "totalThumpers");
            stage = (Integer) ActionContextProbe.g(td, "bendStage");
            dirTo = ActionContextProbe.g(td, "directionToBend");
            dirBent = ActionContextProbe.g(td, "directionBent");
            health = (Integer) ActionContextProbe.g(td, "health");
            stages = (Integer) ActionContextProbe.g(td, "stages");
            req = (Integer) ActionContextProbe.g(td, "thumpersToDamage");
            mult = (Float) ActionContextProbe.g(td, "damageMultiplier");
        } catch (Exception e) {
            throw new RuntimeException(e);
        }
        out.printf("THUMPDATA %s total=%d stage=%d stages=%d req=%d health=%d mult=%08x to=%s bent=%s%n",
            tag, total, stage, stages, req, health, Float.floatToRawIntBits(mult),
            dirTo == null ? "null" : dirTo.toString(),
            dirBent == null ? "null" : dirBent.toString());
    }

    static void itemTextures() throws Exception {
        Field uf = Class.forName("sun.misc.Unsafe").getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        sun.misc.Unsafe unsafe = (sun.misc.Unsafe) uf.get(null);
        for (String type : new String[] {
            "UnusableWood", "MetalBar", "Wire", "SheetMetal",
            "NutsBolts", "SteelChunk", "SteelPiece", "Nails", "Screws"
        }) {
            zombie.scripting.objects.Item item = zombie.scripting.ScriptManager.instance.getItem("Base." + type);
            if (item != null && item.normalTexture == null) {
                item.normalTexture = (zombie.core.textures.Texture) unsafe.allocateInstance(zombie.core.textures.Texture.class);
            }
        }
    }

    public static void main(String[] args) throws Exception {
        ServerHarness.run(args[0], out -> {
            GameServer.server = false;
            itemTextures();
            IsoCell cell = IsoWorld.instance.currentCell;
            setupSandboxGrid(cell);

            BrokenFences bf = BrokenFences.getInstance();
            BentFences bent = BentFences.getInstance();

            // Pre-create lightweight dummy zombies for BentFences.getThumpData zombie-count tests
            resetRand(1);
            ArrayList<IsoZombie> dummyZombies = new ArrayList<>();
            for (int i = 0; i < 6; i++) {
                dummyZombies.add(new IsoZombie(cell));
            }

            // 1. SECTION broken_dirs: single wooden N/W fences broken in N, S, W, E
            out.println("SECTION broken_dirs");
            IsoDirections[] card = { IsoDirections.N, IsoDirections.S, IsoDirections.W, IsoDirections.E };
            for (int d = 0; d < 4; d++) {
                clearGrid(cell, true);
                String tile = (d < 2) ? "fencing_01_5" : "fencing_01_4";
                IsoObject f = putTile(cell, 4, 4, tile);
                recalcGrid(cell);
                resetRand(100 + d);
                bf.destroyFence(f, card[d]);
                dumpGrid(out, cell, "dir_" + card[d].name(), 3, 3, 5, 5);
            }

            // 2. SECTION broken_no_floor: north square lacks solid floor -> no debris, no items
            out.println("SECTION broken_no_floor");
            clearGrid(cell, true);
            cell.getGridSquare(OX + 4, OY + 3, 0).getObjects().clear();
            IsoObject fNoFloor = putTile(cell, 4, 4, "fencing_01_5");
            recalcGrid(cell);
            resetRand(200);
            bf.destroyFence(fNoFloor, IsoDirections.N);
            dumpGrid(out, cell, "no_floor_N", 3, 3, 5, 5);

            // 3. SECTION broken_cascade_n: row of 4 N fences, break middle then left -> recursive cascade
            out.println("SECTION broken_cascade_n");
            clearGrid(cell, true);
            IsoObject fn1 = putTile(cell, 2, 4, "fencing_01_33");
            putTile(cell, 3, 4, "fencing_01_32");
            IsoObject fn3 = putTile(cell, 4, 4, "fencing_01_33");
            putTile(cell, 5, 4, "fencing_01_32");
            recalcGrid(cell);
            resetRand(300);
            bf.destroyFence(fn3, IsoDirections.S);
            dumpGrid(out, cell, "cascade_n_step1", 2, 3, 5, 5);
            bf.destroyFence(fn1, IsoDirections.N);
            dumpGrid(out, cell, "cascade_n_step2", 2, 3, 5, 5);

            // 4. SECTION broken_cascade_w: column of 4 W fences, break middle then top -> recursive cascade
            out.println("SECTION broken_cascade_w");
            clearGrid(cell, true);
            IsoObject fw1 = putTile(cell, 4, 2, "fencing_01_35");
            putTile(cell, 4, 3, "fencing_01_34");
            IsoObject fw3 = putTile(cell, 4, 4, "fencing_01_35");
            putTile(cell, 4, 5, "fencing_01_34");
            recalcGrid(cell);
            resetRand(400);
            bf.destroyFence(fw3, IsoDirections.E);
            dumpGrid(out, cell, "cascade_w_step1", 3, 2, 5, 5);
            bf.destroyFence(fw1, IsoDirections.W);
            dumpGrid(out, cell, "cascade_w_step2", 3, 2, 5, 5);

            // 5. SECTION broken_nw_corner: NW corner guards & S/E cascade
            out.println("SECTION broken_nw_corner");
            clearGrid(cell, true);
            IsoObject fNorthAbove = putTile(cell, 4, 3, "fencing_01_34");
            IsoObject fCorner = putTile(cell, 4, 4, "fencing_01_36");
            IsoObject fEast = putTile(cell, 5, 4, "fencing_01_32");
            putTile(cell, 4, 5, "fencing_01_34");
            recalcGrid(cell);
            resetRand(500);
            // Breaking north-above causes damageAdjacent(S) onto NW corner -> ignored because isNW && S
            bf.destroyFence(fNorthAbove, IsoDirections.E);
            dumpGrid(out, cell, "nw_after_north", 3, 3, 5, 5);
            // Breaking east causes damageAdjacent(W) onto NW corner -> damages corner
            bf.destroyFence(fEast, IsoDirections.S);
            dumpGrid(out, cell, "nw_after_east", 3, 3, 5, 5);
            // Breaking the NW corner itself damages S and E
            bf.destroyFence(fCorner, IsoDirections.S);
            dumpGrid(out, cell, "nw_after_corner", 3, 3, 5, 5);

            // 6. SECTION broken_materials: diverse breakable tiles + direct addItems across all 7 materials
            out.println("SECTION broken_materials");
            String[] fenceTiles = {
                "fencing_01_1", "fencing_01_24", "fencing_01_41",
                "carpentry_02_41", "carpentry_02_45", "carpentry_02_49",
                "fencing_01_73", "fencing_01_8"
            };
            for (int i = 0; i < fenceTiles.length; i++) {
                clearGrid(cell, true);
                IsoObject f = putTile(cell, 4, 4, fenceTiles[i]);
                recalcGrid(cell);
                resetRand(600 + i);
                bf.destroyFence(f, IsoDirections.S);
                dumpGrid(out, cell, "mat_" + fenceTiles[i], 4, 4, 4, 4);
            }
            String[] mats = { "Wood", "MetalBars", "MetalWire", "MetalPlates", "MetalScrap", "Nails", "Screws" };
            for (int i = 0; i < mats.length; i++) {
                String spName = findFirstSpriteWithMaterial(mats[i]);
                out.printf("MATSPRITE %s=%s%n", mats[i], spName == null ? "null" : spName);
                if (spName != null) {
                    clearGrid(cell, true);
                    IsoObject o = putTile(cell, 4, 4, spName);
                    recalcGrid(cell);
                    resetRand(700 + i);
                    for (int rep = 0; rep < 4; rep++) {
                        bf.addItems(o, cell.getGridSquare(OX + 4, OY + 4, 0));
                    }
                    dumpGrid(out, cell, "additems_" + mats[i], 4, 4, 4, 4);
                }
            }

            // 7. SECTION broken_thumpable: IsoThumpable breakable fence replaced by IsoObject
            out.println("SECTION broken_thumpable");
            clearGrid(cell, true);
            IsoThumpable th = putThumpable(cell, 4, 4, "carpentry_02_41", true);
            recalcGrid(cell);
            resetRand(800);
            bf.destroyFence(th, IsoDirections.N);
            dumpGrid(out, cell, "thumpable_broken", 3, 3, 5, 5);

            // 8. SECTION bent_stages_collapse: 6-tile chainlink N, getThumpData, 3 bends -> collapse, unbend, reset
            out.println("SECTION bent_stages_collapse");
            SandboxOptions.instance.lore.fenceThumpersRequired.setValue(50);
            SandboxOptions.instance.lore.fenceDamageMultiplier.setValue(1.5);
            clearGrid(cell, true);
            String[] chainN = { "fencing_01_56", "fencing_01_57", "fencing_01_56", "fencing_01_57", "fencing_01_56", "fencing_01_57" };
            IsoObject[] cnObjs = new IsoObject[6];
            for (int i = 0; i < 6; i++) {
                cnObjs[i] = putTile(cell, 2 + i, 6, chainN[i]);
            }
            // Place a breakable fence in the north collapse area (4,5) to test collapse() calling BrokenFences.destroyFence
            putTile(cell, 4, 5, "fencing_01_5");
            recalcGrid(cell);
            // Put zombies on S and N sides for getThumpData
            cell.getGridSquare(OX + 4, OY + 6, 0).getMovingObjects().add(dummyZombies.get(0));
            cell.getGridSquare(OX + 4, OY + 7, 0).getMovingObjects().add(dummyZombies.get(1));
            cell.getGridSquare(OX + 4, OY + 5, 0).getMovingObjects().add(dummyZombies.get(2));
            out.printf("FLAGS stage0 unbent=%b bent=%b bendable=%b%n",
                bent.isUnbentObject(cnObjs[3]), bent.isBentObject(cnObjs[3]), bent.isBendableFence(cnObjs[3]));
            dumpThumpData(out, "stage0_S2_N1", bent.getThumpData(cnObjs[3]));
            // Add 2 more on N so N > S -> directionToBend flips to S
            cell.getGridSquare(OX + 4, OY + 4, 0).getMovingObjects().add(dummyZombies.get(3));
            cell.getGridSquare(OX + 5, OY + 5, 0).getMovingObjects().add(dummyZombies.get(4));
            dumpThumpData(out, "stage0_S2_N3", bent.getThumpData(cnObjs[3]));
            // Clear moving objects before bends so collapse doesn't mutate dummy zombies
            for (int y = OY; y < OY + 16; y++) {
                for (int x = OX; x < OX + 16; x++) {
                    cell.getGridSquare(x, y, 0).getMovingObjects().clear();
                }
            }
            resetRand(900);
            bent.bendFence(cnObjs[3], IsoDirections.N);
            out.printf("FLAGS stage1 unbent=%b bent=%b%n", bent.isUnbentObject(cnObjs[3]), bent.isBentObject(cnObjs[3]));
            dumpThumpData(out, "stage1", bent.getThumpData(cnObjs[3]));
            dumpGrid(out, cell, "bent_n_stage1", 2, 3, 7, 7);

            bent.bendFence(cnObjs[3], IsoDirections.N);
            dumpGrid(out, cell, "bent_n_stage2", 2, 3, 7, 7);

            bent.bendFence(cnObjs[3], IsoDirections.N);
            out.printf("FLAGS stage3 unbent=%b bent=%b collapsed45=%b%n",
                bent.isUnbentObject(cnObjs[3]), bent.isBentObject(cnObjs[3]),
                bent.getCollapsedFence(cell.getGridSquare(OX + 4, OY + 5, 0)) != null);
            dumpGrid(out, cell, "bent_n_stage3_collapse", 2, 3, 7, 7);

            bent.unbendFence(cnObjs[3]);
            dumpGrid(out, cell, "bent_n_after_unbend", 2, 3, 7, 7);

            bent.resetFence(cnObjs[3]);
            dumpGrid(out, cell, "bent_n_after_reset", 2, 3, 7, 7);

            // 9. SECTION bent_opposite_smash: bend N then bend S -> doSmash -> smashFence
            out.println("SECTION bent_opposite_smash");
            clearGrid(cell, true);
            IsoObject[] smObjs = new IsoObject[6];
            for (int i = 0; i < 6; i++) {
                smObjs[i] = putTile(cell, 2 + i, 6, chainN[i]);
            }
            recalcGrid(cell);
            resetRand(1000);
            bent.bendFence(smObjs[3], IsoDirections.N);
            bent.bendFence(smObjs[3], IsoDirections.S);
            dumpGrid(out, cell, "opposite_smash", 2, 5, 7, 7);

            // 10. SECTION bent_blocked_collapse: wall blocks collapse (checkCanCollapse false)
            out.println("SECTION bent_blocked_collapse");
            clearGrid(cell, true);
            IsoObject[] blObjs = new IsoObject[6];
            for (int i = 0; i < 6; i++) {
                blObjs[i] = putTile(cell, 2 + i, 6, chainN[i]);
            }
            putTile(cell, 4, 4, "walls_exterior_house_01_32");
            recalcGrid(cell);
            resetRand(1100);
            bent.bendFence(blObjs[3], IsoDirections.N);
            bent.bendFence(blObjs[3], IsoDirections.N);
            bent.bendFence(blObjs[3], IsoDirections.N);
            dumpGrid(out, cell, "blocked_collapse", 2, 3, 7, 7);

            // 11. SECTION bent_wood_debris: 3-tile tall wood fence (doDebris on collapse stage)
            out.println("SECTION bent_wood_debris");
            clearGrid(cell, true);
            IsoObject[] wdObjs = new IsoObject[3];
            for (int i = 0; i < 3; i++) {
                wdObjs[i] = putTile(cell, 4 + i, 6, "fencing_01_73");
            }
            recalcGrid(cell);
            resetRand(1200);
            bent.bendFence(wdObjs[1], IsoDirections.N);
            dumpGrid(out, cell, "wood_stage1", 3, 5, 7, 7);
            bent.bendFence(wdObjs[1], IsoDirections.N);
            dumpGrid(out, cell, "wood_stage2_debris", 3, 5, 7, 7);

            // 12. SECTION bent_west_corner: 6-tile chainlink W with NW corner tile fencing_01_60
            out.println("SECTION bent_west_corner");
            clearGrid(cell, true);
            String[] chainW = { "fencing_01_60", "fencing_01_58", "fencing_01_59", "fencing_01_58", "fencing_01_59", "fencing_01_58" };
            IsoObject[] cwObjs = new IsoObject[6];
            for (int i = 0; i < 6; i++) {
                cwObjs[i] = putTile(cell, 6, 2 + i, chainW[i]);
            }
            recalcGrid(cell);
            resetRand(1300);
            bent.bendFence(cwObjs[3], IsoDirections.W);
            bent.bendFence(cwObjs[3], IsoDirections.W);
            bent.bendFence(cwObjs[3], IsoDirections.W);
            dumpGrid(out, cell, "west_corner_collapse", 3, 2, 7, 7);

            // 13. SECTION bent_disabled: FenceThumpersRequired=0 disables BentFences
            out.println("SECTION bent_disabled");
            SandboxOptions.instance.lore.fenceThumpersRequired.setValue(0);
            clearGrid(cell, true);
            IsoObject[] disObjs = new IsoObject[3];
            for (int i = 0; i < 3; i++) {
                disObjs[i] = putTile(cell, 4 + i, 6, "fencing_01_73");
            }
            recalcGrid(cell);
            out.printf("ENABLED=%b%n", bent.isEnabled());
            dumpThumpData(out, "disabled", bent.getThumpData(disObjs[1]));
            GameServer.server = true;
        });
    }
}
