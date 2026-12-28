import java.io.File;
import java.io.PrintStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Comparator;
import java.util.List;
import java.util.TreeMap;
import java.util.TreeSet;
import zombie.ChunkMapFilenames;
import zombie.ZomboidFileSystem;
import zombie.characters.IsoPlayer;
import zombie.characters.SurvivorDesc;
import zombie.core.Core;
import zombie.core.random.RandStandard;
import zombie.iso.BuildingDef;
import zombie.iso.IsoCamera;
import zombie.iso.IsoCell;
import zombie.iso.IsoChunk;
import zombie.iso.IsoChunkMap;
import zombie.iso.IsoGridSquare;
import zombie.iso.IsoWorld;
import zombie.iso.fboRenderChunk.FBORenderCell;
import zombie.iso.fboRenderChunk.FBORenderCutaways;
import zombie.network.GameServer;
import zombie.ui.SpeedControls;
import zombie.ui.UIManager;

// Oracle probe (tools/oracle.sh cutaway): the ORIGINAL zombie.iso.fboRenderChunk.FBORenderCutaways and the cutaway part
// of IsoCell (SetCutawayRoomsForPlayer, GetBuildingsInFrontOfCharacter, GetSquaresAroundPlayerSquare, IsoGridOcclusionData)
// and of IsoGridSquare (the player cutaway flags and their 750 ms lock) over the chunks a single-player Continue loads.
//
// World: the chunk window of `chunkload` (ChunkLoadProbe): the ORIGINAL IsoChunk.LoadChunk + loadInWorldStreamerThread of
// every chunk the World Streamer kept, in the streamer's order (CellLoadProbe's log), inside the booted oracle server. The
// loaded chunks are then put in player 0's chunk map of the server's cell (IsoChunkMap.setChunkDirect's placement: slot
// wx - worldX + width / 2), `loaded = true`, every square's `nav` links made by doGridNav over the cell (what
// IsoChunk.doLoadGridsquare's ConnectNewSquare calls do), `adjacentChunkLoadedCounter` as IsoChunk.checkAdjacentChunks
// leaves it (once per chunk, in load order, with every chunk already in the map), and the cutaway levels of every chunk
// built with ChunkLevelsData.recreateLevel for minLevel..maxLevel in load order (IsoChunk.loadInMainThread's end). GameServer.server is
// false from then on (the Continue is single player): IsoCell.getGridSquare reads the chunk map.
//
// Player and camera: a real IsoPlayer (players[0], not aiming, joypad -1) put at each position, IsoCamera.frameState set
// the way FrameState.set does (camCharacterX/Y/Z/Square, playerIndex 0, offscreen 1920x1080 centred on the player, zoom 1),
// the cell's playerWindowPeekingRoomId -1 (nobody peeks: IsoCell.update never ran). Visibility: LightingJNI never ran, so
// every square's isCouldSee / isCanSee / getCanSee is false (the port takes it as an input: here all false).
//
// Clock: FBORenderCutaways' System.currentTimeMillis is redirected by ClockAgent (-javaagent) to ClockAgent.time, set per frame.
//
// Frame (FBORenderCell.renderTilesInternal): CalculatePointsOfInterest, CalculateBuildingsToCollapse, checkHiddenBuildingLevels
// (recalculateGridStacks), then checkPlayerRoom, SetCutawayRoomsForPlayer, checkExteriorWalls, checkSlopedSurfaces,
// checkOccludedRooms and, when any of them (or the rest) forced it, doCutawayVisitSquares; playerCutawaysDirty[0] = false.
//   CutawayProbe <scratch> <save dir> <worldXa> <worldYa> <chunkGridWidth> <minX> <minY> <maxX> <maxY>
public class CutawayProbe {
    static Field find(Class<?> c, String n) throws Exception {
        for (Class<?> k = c; k != null; k = k.getSuperclass()) {
            try {
                Field f = k.getDeclaredField(n);
                f.setAccessible(true);
                return f;
            } catch (NoSuchFieldException e) { }
        }
        throw new NoSuchFieldException(c + "." + n);
    }
    static Object g(Object o, String n) throws Exception { return find(o.getClass(), n).get(o); }
    static void s(Object o, String n, Object v) throws Exception { find(o.getClass(), n).set(o, v); }
    static Object gs(Class<?> c, String n) throws Exception { return find(c, n).get(null); }
    static void ss(Class<?> c, String n, Object v) throws Exception { find(c, n).set(null, v); }
    static Object call(Object o, String n, Class<?>[] t, Object... args) throws Exception {
        Method m = o.getClass().getDeclaredMethod(n, t);
        m.setAccessible(true);
        return m.invoke(o, args);
    }

    /** One frame of the walk: where the player stands and faces, and the clock. */
    record Pos(String name, float x, float y, float z, float fx, float fy, long time) { }

    static final long T0 = 1_000_000L;
    static final List<Pos> WALK = new ArrayList<>();
    static {
        // filled by position(...) calls below; the table lives in tests/cutaway_positions.txt
    }

    static final Comparator<IsoChunk> BY_XY = Comparator.<IsoChunk>comparingInt(c -> c.wy).thenComparingInt(c -> c.wx);

    static int b(boolean v) { return v ? 1 : 0; }

    static String ids(Iterable<Long> l) {
        StringBuilder sb = new StringBuilder();
        for (Long v : l) sb.append(sb.length() == 0 ? "" : ",").append(v);
        return sb.length() == 0 ? "-" : sb.toString();
    }

    static String ids(gnu.trove.list.array.TLongArrayList l) {
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < l.size(); i++) sb.append(i == 0 ? "" : ",").append(l.get(i));
        return sb.length() == 0 ? "-" : sb.toString();
    }

    static String wall(Object w) throws Exception {
        StringBuilder sb = new StringBuilder();
        FBORenderCutaways.CutawayWall cw = (FBORenderCutaways.CutawayWall) w;
        sb.append(cw.x1).append(' ').append(cw.y1).append(' ').append(cw.x2).append(' ').append(cw.y2);
        return sb.toString();
    }

    static String range(Object w) throws Exception {
        Object[] r = (Object[]) g(w, "playerInRange");
        StringBuilder sb = new StringBuilder();
        for (Object o : r) sb.append(o.toString().charAt(0));
        return sb.toString();
    }

    static String mask(Object w) throws Exception {
        int[] m = (int[]) g(w, "occludedSquaresMaskForSeenRooms");
        return Integer.toHexString(m[0]) + "," + Integer.toHexString(m[1]) + "," + Integer.toHexString(m[2]) + "," + Integer.toHexString(m[3]);
    }

    /** The cutaway data of one chunk level, as the oracle compares it: walls, sloped surfaces, orphan structures. */
    static void levelDump(PrintStream out, IsoChunk ch, int z, boolean ranges) throws Exception {
        FBORenderCutaways.ChunkLevelData d = ch.getCutawayData().getDataForLevel(z);
        Object os = g(d, "orphanStructures");
        out.println("L\t" + ch.wx + "\t" + ch.wy + "\t" + z + "\t" + d.exteriorWalls.size() + "\t" + d.allWalls.size() + "\t"
            + d.slopedSurfaces.size() + "\t" + b((Boolean) g(os, "hasOrphanStructures")) + "\t" + Long.toHexString((Long) g(os, "isOrphanStructureSquare"))
            + "\t" + g(d, "adjacentChunkLoadedCounter") + "\t" + g(os, "adjacentChunkLoadedCounter")
            + "\t" + b(d.hasCutawayNorthWallsOnWestEdge) + b(d.hasCutawayNorthWallsOnEastEdge) + b(d.hasCutawayWestWallsOnNorthEdge)
            + b(d.hasCutawayWestWallsOnSouthEdge));
        for (FBORenderCutaways.CutawayWall w : d.exteriorWalls)
            out.println("EW\t" + wall(w) + "\t" + ids((gnu.trove.list.array.TLongArrayList) g(w, "occludedRoomIds")) + (ranges ? "\t" + range(w) + "\t" + mask(w) : ""));
        for (FBORenderCutaways.CutawayWall w : d.allWalls)
            out.println("AW\t" + wall(w) + "\t" + ids((gnu.trove.list.array.TLongArrayList) g(w, "occludedRoomIds")) + (ranges ? "\t" + range(w) + "\t" + mask(w) : ""));
        for (FBORenderCutaways.SlopedSurface w : d.slopedSurfaces) {
            Object[] r = (Object[]) g(w, "playerInRange");
            StringBuilder sb = new StringBuilder();
            for (Object o : r) sb.append(o.toString().charAt(0));
            out.println("SS\t" + w.x1 + "\t" + w.y1 + "\t" + w.x2 + "\t" + w.y2 + (ranges ? "\t" + sb : ""));
        }
        if (ranges) {
            Object[] r = (Object[]) g(os, "playerInRange");
            StringBuilder sb = new StringBuilder();
            for (Object o : r) sb.append(o.toString().charAt(0));
            if ((Boolean) g(os, "hasOrphanStructures")) out.println("OS\t" + sb);
        }
    }

    static IsoGridSquare[] allSquares(IsoChunk ch, int z) { return ch.getSquaresForLevel(z); }

    /** The render levels' dirty flags of one chunk, both zoom slots of every two-level block. */
    static String dirty(IsoChunk ch) throws Exception {
        Object rl = ch.getRenderLevels(0);
        Object[] fbos = (Object[]) g(rl, "fbos");
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < fbos.length; i++) {
            Object[] zi = (Object[]) g(fbos[i], "zoomInfo");
            long f0 = (Long) g(zi[0], "dirtyFlags"), f1 = (Long) g(zi[1], "dirtyFlags");
            if (f0 != 0 || f1 != 0) sb.append(sb.length() == 0 ? "" : " ").append(i).append(':').append(Long.toHexString(f0)).append('/').append(Long.toHexString(f1));
        }
        return sb.length() == 0 ? "-" : sb.toString();
    }

    static List<Pos> readWalk(String file) throws Exception {
        List<Pos> l = new ArrayList<>();
        for (String line : Files.readAllLines(new File(file).toPath())) {
            line = line.trim();
            if (line.isEmpty() || line.startsWith("#")) continue;
            String[] w = line.split("\\s+");
            l.add(new Pos(w[0], Float.parseFloat(w[1]), Float.parseFloat(w[2]), Float.parseFloat(w[3]), Float.parseFloat(w[4]),
                Float.parseFloat(w[5]), T0 + Long.parseLong(w[6])));
        }
        return l;
    }

    public static void main(String[] a) throws Throwable {
        File save = new File(a[1]);
        int xa = Integer.parseInt(a[2]), ya = Integer.parseInt(a[3]), width = Integer.parseInt(a[4]);
        List<Pos> walk = readWalk(a[a.length - 1]);
        String[] cl = Arrays.copyOfRange(a, 1, 9);
        // the original's job order (wx, wy, loadInWorldStreamerThread called)
        List<int[]> jobs = new ArrayList<>();
        for (String line : CellLoadProbe.run(cl).split("\n")) {
            String[] w = line.split(" ");
            if (w[0].equals("LoadChunk")) jobs.add(new int[]{Integer.parseInt(w[1]), Integer.parseInt(w[2]), 0});
            if (w[0].equals("loadInWorldStreamerThread")) {
                int[] last = jobs.get(jobs.size() - 1);
                if (last[0] != Integer.parseInt(w[1]) || last[1] != Integer.parseInt(w[2])) throw new IllegalStateException(line);
                last[2] = 1;
            }
        }
        ServerHarness.run(a[0], new File[0], out -> {
            ChunkSaveProbe.setUp(save);
            File copy = new File(ZomboidFileSystem.instance.getGameModeCacheDir(), "cutaway");
            for (int[] j : jobs) {
                File src = new File(save, "map" + File.separator + j[0] + File.separator + j[1] + ".bin");
                if (!src.exists()) continue;
                File dst = new File(copy, "map" + File.separator + j[0] + File.separator + j[1] + ".bin");
                dst.getParentFile().mkdirs();
                Files.copy(src.toPath(), dst.toPath(), StandardCopyOption.REPLACE_EXISTING);
            }
            Core.gameSaveWorld("cutaway");
            ChunkMapFilenames.instance = new ChunkMapFilenames();
            Field rf = zombie.core.random.RandAbstract.class.getDeclaredField("rand");
            rf.setAccessible(true);
            rf.set(RandStandard.INSTANCE, new java.util.Random(12345L));
            var gp = IsoChunk.class.getDeclaredMethod("getFromPool");
            gp.setAccessible(true);
            List<IsoChunk> placed = new ArrayList<>();
            ChunkSaveProbe.onStreamerThread(() -> {
                for (int[] j : jobs) {
                    IsoChunk ch = (IsoChunk) gp.invoke(null);
                    GameServer.server = false;
                    boolean loaded;
                    try {
                        loaded = ch.LoadChunk(j[0], j[1], null);
                        if (loaded && j[2] == 1) ch.loadInWorldStreamerThread();
                    } finally {
                        GameServer.server = true;
                    }
                    if (loaded && j[2] == 1) placed.add(ch);
                }
            });

            // the player of the Continue (PlayerAimProbe's way: a real IsoPlayer on the server's cell)
            IsoCell cell = IsoWorld.instance.currentCell;
            IsoPlayer p = new IsoPlayer(cell, new SurvivorDesc(), xa, ya, 0);
            UIManager.speedControls = new SpeedControls();
            GameServer.server = false;
            IsoPlayer.setInstance(p);
            IsoPlayer.players[0] = p;
            p.setCurrent(null);
            p.dirtyRecalcGridStack = false;

            // player 0's chunk map: IsoCell.getGridSquare reads it
            ss(IsoChunkMap.class, "chunkGridWidth", width);
            ss(IsoChunkMap.class, "chunkWidthInTiles", width * 8);
            IsoChunkMap cm = cell.chunkMap[0];
            cm.ignore = false;
            int wx0 = (int) Math.floor(xa / 8.0F), wy0 = (int) Math.floor(ya / 8.0F);
            cm.setInitialPos(wx0, wy0);
            IsoChunk[] swap = new IsoChunk[width * width];
            s(cm, "chunksSwapA", swap);
            s(cm, "chunksSwapB", new IsoChunk[width * width]);
            s(cm, "readBufferA", true);
            for (IsoChunk c : placed) {
                int x = c.wx - wx0 + width / 2, y = c.wy - wy0 + width / 2;
                if (x < 0 || y < 0 || x >= width || y >= width) continue;
                swap[width * y + x] = c;
                c.loaded = true;
            }
            for (IsoChunk c : placed) for (int z = c.getMinLevel(); z <= c.getMaxLevel(); z++) for (IsoGridSquare sq : c.getSquaresForLevel(z))
                if (sq != null) sq.doGridNav(IsoGridSquare.cellGetSquare);
            Method adj = IsoChunk.class.getDeclaredMethod("checkAdjacentChunks");
            adj.setAccessible(true);
            for (IsoChunk c : placed) adj.invoke(c);
            for (IsoChunk c : placed) for (int z = c.getMinLevel(); z <= c.getMaxLevel(); z++) c.getCutawayData().recreateLevel(z);
            for (int i = 0; i < 4; i++) cell.playerWindowPeekingRoomId[i] = -1L;

            FBORenderCutaways cut = FBORenderCutaways.getInstance();
            cut.cell = cell;
            float zoom = Core.getInstance().getZoom(0);
            out.println("H\t" + Core.tileScale + "\t" + zoom + "\t" + placed.size() + "\t" + b(true) /* 42.23: PerformanceSettings.fboRenderChunk is gone, always on */ + "\t" + IsoCell.maxHeight);

            if (System.getenv("CUTAWAY_DISCOVER") != null) {
                discover(out, cell, placed);
                return;
            }

            // Phase A: the cutaway levels around the save's player, as built (no player yet)
            List<IsoChunk> area = new ArrayList<>();
            for (IsoChunk c : placed) if (Math.abs(c.wx - wx0) <= 2 && Math.abs(c.wy - wy0) <= 2) area.add(c);
            area.sort(BY_XY);
            for (IsoChunk c : area) for (int z = c.getMinLevel(); z <= c.getMaxLevel(); z++) levelDump(out, c, z, false);

            // Phase B: the walk
            for (Pos pos : walk) {
                int pcx = (int) Math.floor(pos.x / 8.0F), pcy = (int) Math.floor(pos.y / 8.0F);
                List<IsoChunk> onScreen = new ArrayList<>();
                for (IsoChunk c : placed) {
                    if (Math.abs(c.wx - pcx) <= 2 && Math.abs(c.wy - pcy) <= 2) {
                        onScreen.add(c);
                        for (int z = c.getMinLevel(); z <= c.getMaxLevel(); z++) c.getRenderLevels(0).setOnScreen(z, true);
                    } else {
                        for (int z = c.getMinLevel(); z <= c.getMaxLevel(); z++) c.getRenderLevels(0).setOnScreen(z, false);
                    }
                }
                onScreen.sort(BY_XY);
                p.setX(pos.x);
                p.setY(pos.y);
                p.setZ(pos.z);
                p.getForwardDirection().set(pos.fx, pos.fy);
                IsoGridSquare sq = cell.getGridSquare((int) Math.floor(pos.x), (int) Math.floor(pos.y), (int) Math.floor(pos.z));
                p.setCurrent(sq);
                IsoCamera.FrameState fs = IsoCamera.frameState;
                fs.playerIndex = 0;
                fs.camCharacterX = pos.x;
                fs.camCharacterY = pos.y;
                fs.camCharacterZ = pos.z;
                fs.camCharacterSquare = sq;
                fs.offscreenWidth = 1920;
                fs.offscreenHeight = 1080;
                fs.offX = zombie.iso.IsoUtils.XToScreen(pos.x, pos.y, pos.z, 0) - 960;
                fs.offY = zombie.iso.IsoUtils.YToScreen(pos.x, pos.y, pos.z, 0) - 540;
                fs.zoom = zoom;
                ClockAgent.time = pos.time;

                out.println("P\t" + pos.name + "\t" + pos.x + "\t" + pos.y + "\t" + pos.z + "\t" + pos.fx + "\t" + pos.fy + "\t" + pos.time
                    + "\t" + (sq == null ? "-" : sq.getRoomID() + "/" + b(sq.getBuilding() != null)) + "\t" + onScreen.size());
                boolean force = false;
                cut.CalculatePointsOfInterest();
                boolean btc = cut.CalculateBuildingsToCollapse();
                boolean hid = cut.checkHiddenBuildingLevels();
                force |= btc;
                force |= hid;
                force |= p.dirtyRecalcGridStack;
                if (force) cut.squareChanged(null);
                boolean room = cut.checkPlayerRoom(0);
                boolean setc = cell.SetCutawayRoomsForPlayer();
                boolean ext = cut.checkExteriorWalls(new ArrayList<>(onScreen));
                boolean slo = cut.checkSlopedSurfaces(new ArrayList<>(onScreen));
                force |= room | setc | ext | slo;
                if (force) cut.squareChanged(null);
                boolean occ = cut.checkOccludedRooms(0, new ArrayList<>(onScreen));
                force |= occ;
                // FBORenderCell.prepareChunksForUpdating: the renderer's per-square "should render" flags of the dirty levels
                @SuppressWarnings("unchecked")
                ArrayList<IsoChunk> list = (ArrayList<IsoChunk>) g(((Object[]) g(FBORenderCell.instance, "perPlayerData"))[0], "onScreenChunks");
                list.clear();
                list.addAll(onScreen);
                call(FBORenderCell.instance, "prepareChunksForUpdating", new Class<?>[]{int.class}, 0);
                if (force) cut.doCutawayVisitSquares(0, new ArrayList<>(onScreen));
                cell.playerCutawaysDirty[0] = false;
                out.println("R\t" + b(btc) + b(hid) + b(room) + b(setc) + b(ext) + b(slo) + b(occ) + b(force) + "\t" + b(cell.occludedByOrphanStructureFlag));
                // points of interest
                Object poiList = g(cut, "pointOfInterest");
                StringBuilder sb = new StringBuilder();
                for (Object o : (List<?>) poiList) {
                    FBORenderCutaways.PointOfInterest poi = (FBORenderCutaways.PointOfInterest) o;
                    sb.append(sb.length() == 0 ? "" : ";").append(poi.x).append(',').append(poi.y).append(',').append(poi.z).append(',').append(b(poi.mousePointer));
                }
                out.println("POI\t" + ((List<?>) poiList).size() + "\t" + sb);
                // buildings to collapse (sorted: the original's THashSet order is its identity hash)
                TreeSet<String> defs = new TreeSet<>();
                for (BuildingDef d : cut.getCollapsedBuildings()) defs.add(d.getX() + "," + d.getY() + "," + d.getX2() + "," + d.getY2());
                out.println("BTC\t" + cut.getCollapsedBuildings().size() + "\t" + String.join(";", defs));
                out.println("CR\t" + ids(cell.tempPlayerCutawayRoomIds.get(0)) + "\t" + Long.toString((Long) g(((Object[]) g(cut, "perPlayerData"))[0], "lastPlayerRoomId")));
                // squares with a cutaway flag, per on-screen chunk level
                for (IsoChunk c : onScreen) {
                    for (int z = c.getMinLevel(); z <= c.getMaxLevel(); z++) {
                        for (IsoGridSquare q : c.getSquaresForLevel(z)) {
                            if (q == null) continue;
                            byte[] tf = (byte[]) g(q, "targetPlayerCutawayFlags");
                            byte[] fl = (byte[]) g(q, "playerCutawayFlags");
                            long[] lk = (long[]) g(q, "playerCutawayFlagLockUntilTimes");
                            if (tf[0] != 0 || fl[0] != 0 || lk[0] != 0)
                                out.println("S\t" + q.x + "\t" + q.y + "\t" + q.z + "\t" + tf[0] + "\t" + fl[0] + "\t" + lk[0] + "\t" + q.getPlayerCutawayFlag(0, 0L)
                                    + "\t" + q.getPlayerCutawayFlag(0, T0 + 5000000L));
                        }
                    }
                }
                // walls the player is in range of, the orphan structures and the chunk edge flags
                for (IsoChunk c : onScreen) {
                    for (int z = c.getMinLevel(); z <= c.getMaxLevel(); z++) {
                        FBORenderCutaways.ChunkLevelData d = c.getCutawayData().getDataForLevel(z);
                        StringBuilder w = new StringBuilder();
                        for (FBORenderCutaways.CutawayWall cw : d.exteriorWalls) {
                            String r = range(cw);
                            if (r.charAt(0) != 'U') w.append("\nXW\t").append(c.wx).append('\t').append(c.wy).append('\t').append(z).append('\t').append(wall(cw)).append('\t').append(r);
                        }
                        for (FBORenderCutaways.CutawayWall cw : d.allWalls) {
                            String r = range(cw);
                            if (r.charAt(0) != 'U') w.append("\nQW\t").append(c.wx).append('\t').append(c.wy).append('\t').append(z).append('\t').append(wall(cw)).append('\t').append(r).append('\t').append(mask(cw));
                        }
                        for (FBORenderCutaways.SlopedSurface ss : d.slopedSurfaces) {
                            Object[] rr = (Object[]) g(ss, "playerInRange");
                            if (rr[0].toString().charAt(0) != 'U')
                                w.append("\nSW\t").append(c.wx).append('\t').append(c.wy).append('\t').append(z).append('\t').append(ss.x1).append(' ').append(ss.y1).append(' ').append(ss.x2).append(' ').append(ss.y2).append('\t').append(rr[0].toString().charAt(0));
                        }
                        Object os = g(d, "orphanStructures");
                        if ((Boolean) g(os, "hasOrphanStructures")) w.append("\nOW\t").append(c.wx).append('\t').append(c.wy).append('\t').append(z).append('\t').append(((Object[]) g(os, "playerInRange"))[0].toString().charAt(0));
                        if (d.hasCutawayNorthWallsOnWestEdge || d.hasCutawayNorthWallsOnEastEdge || d.hasCutawayWestWallsOnNorthEdge || d.hasCutawayWestWallsOnSouthEdge)
                            w.append("\nEE\t").append(c.wx).append('\t').append(c.wy).append('\t').append(z).append('\t').append(b(d.hasCutawayNorthWallsOnWestEdge)).append(b(d.hasCutawayNorthWallsOnEastEdge)).append(b(d.hasCutawayWestWallsOnNorthEdge)).append(b(d.hasCutawayWestWallsOnSouthEdge));
                        if (w.length() > 0) out.println(w.substring(1));
                    }
                }
                for (IsoChunk c : onScreen) {
                    String dd = dirty(c);
                    if (!dd.equals("-")) out.println("D\t" + c.wx + "\t" + c.wy + "\t" + dd);
                    // the renderer redraws every dirty level it shows and clears it (FBORenderChunkManager.endRenderChunkLevel)
                    for (int z = c.getMinLevel(); z <= c.getMaxLevel(); z++) c.getRenderLevels(0).clearDirty(z, zoom);
                }
            }
        }, true);
    }

    /** Not part of the oracle: the buildings of the window, to choose the walk's positions. */
    static void discover(PrintStream out, IsoCell cell, List<IsoChunk> placed) throws Exception {
        TreeMap<String, String> m = new TreeMap<>();
        for (IsoChunk c : placed) for (int z = c.getMinLevel(); z <= c.getMaxLevel(); z++) for (IsoGridSquare q : c.getSquaresForLevel(z)) {
            if (q == null || q.getBuilding() == null) continue;
            BuildingDef d = q.getBuilding().getDef();
            m.put(String.format("%06d,%06d", d.getY(), d.getX()), d.getX() + "," + d.getY() + " - " + d.getX2() + "," + d.getY2() + " levels " + d.getMinLevel() + ".." + d.getMaxLevel() + " rooms " + d.getRooms().size());
        }
        for (var e : m.entrySet()) out.println("B\t" + e.getValue());
        String reg = System.getenv("CUTAWAY_REGION");
        if (reg != null) {
            String[] r = reg.split(",");
            int x1 = Integer.parseInt(r[0]), y1 = Integer.parseInt(r[1]), x2 = Integer.parseInt(r[2]), y2 = Integer.parseInt(r[3]);
            for (int z = 0; z <= 3; z++) {
                out.println("Z\t" + z);
                for (int y = y1; y <= y2; y++) {
                    StringBuilder sb = new StringBuilder();
                    sb.append(y).append(' ');
                    for (int x = x1; x <= x2; x++) {
                        IsoGridSquare q = cell.getGridSquare(x, y, z);
                        char ch = '_';
                        if (q != null) {
                            var F = zombie.iso.SpriteDetails.IsoFlagType.class;
                            boolean n = q.has(zombie.iso.SpriteDetails.IsoFlagType.WallN) || q.has(zombie.iso.SpriteDetails.IsoFlagType.WallNW) || q.has(zombie.iso.SpriteDetails.IsoFlagType.DoorWallN) || q.has(zombie.iso.SpriteDetails.IsoFlagType.WindowN);
                            boolean w = q.has(zombie.iso.SpriteDetails.IsoFlagType.WallW) || q.has(zombie.iso.SpriteDetails.IsoFlagType.WallNW) || q.has(zombie.iso.SpriteDetails.IsoFlagType.DoorWallW) || q.has(zombie.iso.SpriteDetails.IsoFlagType.WindowW);
                            ch = n && w ? '+' : n ? '-' : w ? '|' : (q.getRoomID() != -1 ? 'o' : '.');
                        }
                        sb.append(ch);
                    }
                    out.println(sb);
                }
            }
        }
    }
}
