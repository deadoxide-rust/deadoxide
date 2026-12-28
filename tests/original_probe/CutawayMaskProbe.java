import java.io.File;
import java.io.InputStream;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.CodeBuilder;
import java.lang.classfile.MethodTransform;
import java.lang.classfile.Opcode;
import java.lang.classfile.instruction.FieldInstruction;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Collections;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.TreeSet;

/** Oracle probe (tools/oracle.sh cutawaymask): the ORIGINAL zombie.iso.IsoGridSquare.DoCutawayShader and
 * DoCutawayShaderSprite (the choice of the cutaway mask texture and source rectangle of a wall), plus the original's
 * private hasCutawayCapableWallNorth / hasCutawayCapableWallWest and calculateCutawayOutlineAlpha, over the REAL tile
 * definitions (the loading sequence of IsoWorld.init, as TileDefsProbe runs it) and real IsoGridSquare objects.
 * IsoGridSquare is loaded child-first from the jar and ONLY the bytes of those two methods are rewritten: every call into
 * the GL layer is redirected to this class, which logs the arguments (SpriteRenderer.setCutawayTexture / 2 /
 * setExtraWallShaderParams, TileDepthMapManager.getTextureForPreset, renderWallTileOnly, DoCutawayShaderAttached,
 * IndieGL.bindShader) or answers a fixed value (Texture.getSharedTexture: stub textures with a known name and id,
 * getVertLight 0, the blacked-out check false, Core.debug false, hasMipMaps true). The reads of static render state
 * (PerformanceSettings.fboRenderChunk, FBORenderCell.lowestCutawayObjectN/W and renderWindowFrameOutline, Core.tileScale)
 * are the probe's inputs. Everything else (the texture/rectangle logic, PZMath.tryParseInt, PropertyContainer lookups,
 * getAdjacentSquare, getWall, getGarageDoor, String.replaceAll, Integer.parseInt) is the original's own code.
 * Args: <scratch cache dir> (ZomboidFileSystem's cache dir; the probe only reads media/).
 * Output: one line per call, `<section> <inputs> | <events in call order>`; see tests in the Rust printer
 * (pz-dump-cutawaymask.rs), which must print the same bytes. */
public class CutawayMaskProbe {
    static final StringBuilder out = new StringBuilder();
    static ClassLoader game;

    // ---- state the redirects read / write ----
    static boolean fbo, outlineFlag;
    static Object lowestN, lowestW;
    static final boolean[] loaded = new boolean[4];
    static int tileScale = 2;
    static Object spriteTexture;
    static int stubW, stubH;
    static float stubOffY;
    static final List<String> ev = new ArrayList<>();
    static final IdentityHashMap<Object, String> texName = new IdentityHashMap<>();
    static final IdentityHashMap<Object, Integer> texId = new IdentityHashMap<>();
    static final Object[] good = new Object[4], bad = new Object[4];
    static Object wallShaper;
    static final String[] TEX = {"wallcutaways.png", "windowframe_cutaways.png", "windowframe_cutaways_2.png", "windowframe_cutaways_3.png"};

    // ---- reflection helpers (every game class is loaded by `game`) ----
    static Class<?> cls(String n) throws Exception { return game.loadClass(n); }
    static Object get(Object o, String c, String n) throws Exception {
        Field f = cls(c).getDeclaredField(n);
        f.setAccessible(true);
        return f.get(o);
    }
    static void set(Object o, String c, String n, Object v) throws Exception {
        Field f = cls(c).getDeclaredField(n);
        f.setAccessible(true);
        f.set(o, v);
    }
    static Object call(Object o, String c, String n, Class<?>[] t, Object... a) throws Exception {
        Method m = cls(c).getDeclaredMethod(n, t);
        m.setAccessible(true);
        return m.invoke(o, a);
    }
    static Object enumVal(String c, String n) throws Exception {
        for (Object e : cls(c).getEnumConstants()) if (((Enum<?>) e).name().equals(n)) return e;
        throw new IllegalArgumentException(c + "." + n);
    }
    static sun.misc.Unsafe unsafe;
    static Object alloc(String c) throws Exception { return unsafe.allocateInstance(cls(c)); }

    static final String IGS = "zombie.iso.IsoGridSquare", OBJ = "zombie.iso.IsoObject", SPR = "zombie.iso.sprite.IsoSprite",
        PC = "zombie.core.properties.PropertyContainer", FLAG = "zombie.iso.SpriteDetails.IsoFlagType", DIR = "zombie.iso.IsoDirections";

    // ---- the redirected calls (receiver first, game-class types as Object) ----
    public static Object Texture_getSharedTexture(String name, int flags) {
        for (int i = 0; i < 4; i++) {
            if (name.equals("media/" + TEX[i])) return loaded[i] ? good[i] : (i % 2 == 0 ? bad[i] : null);
        }
        throw new IllegalStateException(name);
    }
    public static int Texture_getID(Object t) { return texId.get(t); }
    public static Object Texture_getTextureId(Object t) { return null; }
    public static boolean TextureID_hasMipMaps(Object id) { return true; }
    public static int Texture_getWidth(Object t) { return stubW; }
    public static int Texture_getHeight(Object t) { return stubH; }
    public static float Texture_getOffsetY(Object t) { return stubOffY; }
    public static int IsoGridSquare_getVertLight(Object sq, int a, int b) { return 0; }
    public static boolean FBORenderCell_isBlackedOutBuildingSquare(Object c, Object sq) { return false; }
    public static float FBORenderCell_getBlackedOutRoomFadeRatio(Object c, Object sq) { return 0.0F; }
    public static void IsoObject_setAlpha(Object o, int pi, float a) { ev.add("alpha " + Float.floatToIntBits(a)); }
    public static void IsoObject_renderWallTileOnly(Object o, Object dir, float x, float y, float z, Object ci, Object sh,
        java.util.function.Consumer<?> m) { ev.add(dir == null ? "draw" : "pre " + dir); }
    public static void IsoObject_renderAttachedAndOverlaySprites(Object o, Object dir, float x, float y, float z, Object ci,
        boolean a, boolean b, Object sh, java.util.function.Consumer<?> m) { ev.add("overlay"); }
    public static Object IsoObject_getForwardIsoDirection(Object o) { return null; }
    public static void SpriteRenderer_setCutawayTexture(Object r, Object tex, int x, int y, int w, int h) {
        ev.add("tex " + texName.get(tex) + " " + x + " " + y + " " + w + " " + h);
    }
    public static void SpriteRenderer_setCutawayTexture2(Object r, Object tex, int x, int y, int w, int h) {
        ev.add("tex2 " + x + " " + y + " " + w + " " + h);
    }
    public static void SpriteRenderer_setExtraWallShaderParams(Object r, Object p) { ev.add("extra " + p); }
    public static void SpriteRenderer_clearCutawayTexture(Object r) { ev.add("clear"); }
    public static void SpriteRenderer_clearUseVertColorsArray(Object r) { ev.add("clearverts"); }
    public static Object TileDepthMapManager_getTextureForPreset(Object m, Object preset) { ev.add("depth " + preset); return null; }
    public static void CutawayAttachedModifier_setDir(Object m, Object d) { ev.add("mod " + d); }
    public static void IsoGridSquare_DoCutawayShaderAttached(Object self, Object obj, Object dir, Object tex2, boolean nwl, Object li,
        int x, int y, int w, int h, int c0, int c1, int c2, int c3, Object render) {
        ev.add("attached " + dir + " " + x + " " + y + " " + w + " " + h + " " + render);
    }
    public static void IndieGL_glBlendFunc(int a, int b) { ev.add("blend"); }
    public static void IsoGridSquare_setBlendFunc() { ev.add("blend"); }
    public static void IndieGL_bindShader(Object sh, Object sprite, Object dir, Object mod, Object cb) { ev.add("bind " + dir); }
    public static Object IsoGridSquare_CutawayNoDepthShader_getInstance() { return null; }
    public static Object IsoSprite_getTextureForCurrentFrame(Object sprite, Object dir) { return spriteTexture; }
    public static boolean get_PerformanceSettings_fboRenderChunk() { return fbo; }
    public static Object get_FBORenderCell_lowestCutawayObjectN() { return lowestN; }
    public static Object get_FBORenderCell_lowestCutawayObjectW() { return lowestW; }
    public static int get_Core_tileScale() { return tileScale; }
    public static Object get_WallShaperWhole_instance() { return wallShaper; }
    public static boolean get_renderWindowFrameOutline() { return outlineFlag; }

    // ---- the bytecode rewrite ----
    static final ClassDesc PROBE = ClassDesc.of("CutawayMaskProbe");
    static final ClassDesc OBJC = ConstantDescs.CD_Object;
    static final Set<String> INVOKES = Set.of(
        "zombie/core/textures/Texture.getSharedTexture", "zombie/core/textures/Texture.getID", "zombie/core/textures/Texture.getTextureId",
        "zombie/core/textures/TextureID.hasMipMaps", "zombie/core/textures/Texture.getWidth", "zombie/core/textures/Texture.getHeight",
        "zombie/core/textures/Texture.getOffsetY", "zombie/iso/IsoGridSquare.getVertLight",
        "zombie/iso/fboRenderChunk/FBORenderCell.isBlackedOutBuildingSquare", "zombie/iso/fboRenderChunk/FBORenderCell.getBlackedOutRoomFadeRatio",
        "zombie/iso/IsoObject.setAlpha", "zombie/iso/IsoObject.renderWallTileOnly", "zombie/iso/IsoObject.renderAttachedAndOverlaySprites",
        "zombie/iso/IsoObject.getForwardIsoDirection", "zombie/core/SpriteRenderer.setCutawayTexture", "zombie/core/SpriteRenderer.setCutawayTexture2",
        "zombie/core/SpriteRenderer.setExtraWallShaderParams", "zombie/core/SpriteRenderer.clearCutawayTexture",
        "zombie/core/SpriteRenderer.clearUseVertColorsArray", "zombie/tileDepth/TileDepthMapManager.getTextureForPreset",
        "zombie/tileDepth/CutawayAttachedModifier.setDir", "zombie/iso/IsoGridSquare.DoCutawayShaderAttached", "zombie/IndieGL.glBlendFunc",
        "zombie/iso/IsoGridSquare.setBlendFunc", "zombie/IndieGL.bindShader", "zombie/iso/IsoGridSquare$CutawayNoDepthShader.getInstance",
        "zombie/iso/sprite/IsoSprite.getTextureForCurrentFrame");
    static final Set<String> STATIC_NULL = Set.of("zombie/core/SpriteRenderer.instance", "zombie/iso/fboRenderChunk/FBORenderCell.instance",
        "zombie/tileDepth/TileDepthMapManager.instance", "zombie/tileDepth/CutawayAttachedModifier.instance",
        "zombie/iso/IsoGridSquare$CircleStencilShader.instance", "zombie/iso/IsoCamera.frameState");
    static final Set<String> STATIC_CALL = Set.of("zombie/core/PerformanceSettings.fboRenderChunk",
        "zombie/iso/fboRenderChunk/FBORenderCell.lowestCutawayObjectN", "zombie/iso/fboRenderChunk/FBORenderCell.lowestCutawayObjectW",
        "zombie/core/Core.tileScale", "zombie/iso/sprite/shapers/WallShaperWhole.instance");
    static final Set<String> used = new TreeSet<>();

    static String simple(String owner) { return owner.substring(owner.lastIndexOf('/') + 1).replace('$', '_'); }
    static ClassDesc mapType(ClassDesc c) {
        if (c.isPrimitive() || c.descriptorString().startsWith("Ljava/")) return c;
        return OBJC;
    }

    static byte[] transform(byte[] bytes) {
        ClassFile cf = ClassFile.of();
        return cf.transformClass(cf.parse(bytes), ClassTransform.transformingMethods(
            m -> m.methodName().stringValue().equals("DoCutawayShader") || m.methodName().stringValue().equals("DoCutawayShaderSprite"),
            MethodTransform.transformingCode((cb, ce) -> {
                if (ce instanceof InvokeInstruction ii) {
                    String key = ii.owner().asInternalName() + "." + ii.name().stringValue();
                    if (INVOKES.contains(key)) {
                        List<ClassDesc> ps = new ArrayList<>();
                        if (ii.opcode() != Opcode.INVOKESTATIC) ps.add(OBJC);
                        for (ClassDesc p : ii.typeSymbol().parameterList()) ps.add(mapType(p));
                        ClassDesc orig = ii.typeSymbol().returnType();
                        ClassDesc ret = mapType(orig);
                        cb.invokestatic(PROBE, simple(ii.owner().asInternalName()) + "_" + ii.name().stringValue(), MethodTypeDesc.of(ret, ps));
                        if (ret == OBJC && !orig.equals(OBJC)) cb.checkcast(orig);
                        used.add(key);
                        return;
                    }
                    // the capability tests are NOT redirected: they are the code under test
                } else if (ce instanceof FieldInstruction fi) {
                    String key = fi.owner().asInternalName() + "." + fi.name().stringValue();
                    if (fi.opcode() == Opcode.GETSTATIC) {
                        if (STATIC_NULL.contains(key)) { cb.aconst_null(); used.add(key); return; }
                        if (key.equals("zombie/core/Core.debug")) { cb.iconst_0(); used.add(key); return; }
                        if (STATIC_CALL.contains(key)) {
                            ClassDesc orig = fi.typeSymbol();
                            ClassDesc ret = mapType(orig);
                            cb.invokestatic(PROBE, "get_" + simple(fi.owner().asInternalName()) + "_" + fi.name().stringValue(), MethodTypeDesc.of(ret));
                            if (ret == OBJC && !orig.equals(OBJC)) cb.checkcast(orig);
                            used.add(key);
                            return;
                        }
                    } else if (fi.opcode() == Opcode.GETFIELD) {
                        if (key.equals("zombie/iso/fboRenderChunk/FBORenderCell.renderWindowFrameOutline")) {
                            cb.pop();
                            cb.invokestatic(PROBE, "get_renderWindowFrameOutline", MethodTypeDesc.of(ConstantDescs.CD_boolean));
                            used.add(key);
                            return;
                        }
                        if (key.equals("zombie/iso/IsoCamera$FrameState.playerIndex")) { cb.pop(); cb.iconst_0(); used.add(key); return; }
                    }
                }
                cb.with(ce);
            })));
    }

    // ---- sprites, objects, squares ----
    static Object sm;
    static String sprName(Object s) throws Exception { return (String) get(s, SPR, "name"); }
    static Object props(Object s) throws Exception { return call(s, SPR, "getProperties", new Class<?>[0]); }
    static boolean hasFlag(Object s, String flag) throws Exception {
        return (Boolean) call(props(s), PC, "has", new Class<?>[]{cls(FLAG)}, enumVal(FLAG, flag));
    }
    static String prop(Object s, String name) throws Exception { return (String) call(props(s), PC, "get", new Class<?>[]{String.class}, name); }
    static boolean hasProp(Object s, String name) throws Exception { return (Boolean) call(props(s), PC, "has", new Class<?>[]{String.class}, name); }
    static String tileType(Object s) throws Exception { return ((Enum<?>) call(s, SPR, "getTileType", new Class<?>[0])).name(); }

    static Object newSprite(String name, String... flags) throws Exception {
        Object s = cls(SPR).getConstructor(cls("zombie.iso.sprite.IsoSpriteManager")).newInstance(sm);
        set(s, SPR, "name", name);
        for (String f : flags) call(props(s), PC, "set", new Class<?>[]{cls(FLAG)}, enumVal(FLAG, f));
        return s;
    }
    static void setProp(Object sprite, String name, String value) throws Exception {
        call(props(sprite), PC, "set", new Class<?>[]{String.class, String.class}, name, value);
    }
    static Object newObject(Object sprite) throws Exception {
        Object o = alloc(OBJ);
        set(o, OBJ, "sprite", sprite);
        Object info = java.lang.reflect.Array.newInstance(cls("zombie.iso.fboRenderChunk.ObjectRenderInfo"), 4);
        set(o, OBJ, "renderInfo", info);
        return o;
    }
    static Object newSquare() throws Exception {
        return cls(IGS).getConstructor(cls("zombie.iso.IsoCell"), cls("zombie.iso.SliceY"), int.class, int.class, int.class)
            .newInstance(null, null, 0, 0, 0);
    }
    static void addToSquare(Object sq, Object obj) throws Exception {
        Object list = get(sq, IGS, "objects");
        // 42.23: square objects are exposed as java.util.List.
        call(list, "java.util.List", "add", new Class<?>[]{Object.class}, obj);
        set(obj, OBJ, "square", sq);
        Object sprite = get(obj, OBJ, "sprite");
        call(get(sq, IGS, "properties"), PC, "AddProperties", new Class<?>[]{cls(PC)}, props(sprite));
    }
    static void nav(Object sq, String dir, Object other) throws Exception {
        call(sq, IGS, "setAdjacentSquare", new Class<?>[]{cls(DIR), cls(IGS)}, enumVal(DIR, dir), other);
    }

    static String b(boolean v) { return v ? "1" : "0"; }
    static String fl(int[] f) { return "" + f[0] + f[1] + f[2] + f[3] + f[4]; }
    static String events(boolean compact) {
        StringBuilder sb = new StringBuilder();
        for (String e : ev) {
            if (compact && !e.startsWith("tex ")) continue;
            if (sb.length() > 0) sb.append(" ; ");
            sb.append(e);
        }
        return sb.toString();
    }
    static int[] flagsOf(int i) { return new int[]{(i >> 8) & 3, (i >> 6) & 3, (i >> 4) & 3, (i >> 2) & 3, i & 3}; }
    static final int[][] FLAGS_B = {{0, 0, 0, 0, 0}, {1, 2, 3, 0, 1}};
    static final int[] CAPS_B = {0, 31};

    static Object selfYes, selfNo, sqNYes, sqWYes, sqNo;
    static Object plainWall, plainWallSE;

    /** Place the neighbour squares for capability bits k (bit0 N-wall of E, bit1 N-wall of W, bit2 W-wall of N, bit3 W-wall of S,
     * bit4 N-wall of the square itself) and return the square to call on. */
    static Object place(int k) throws Exception {
        Object self = (k & 16) != 0 ? selfYes : selfNo;
        nav(self, "N", (k & 4) != 0 ? sqWYes : sqNo);
        nav(self, "S", (k & 8) != 0 ? sqWYes : sqNo);
        nav(self, "W", (k & 2) != 0 ? sqNYes : sqNo);
        nav(self, "E", (k & 1) != 0 ? sqNYes : sqNo);
        return self;
    }

    static String shader(Object self, Object obj, String dir, int[] f, boolean[] bw, int gate, int[] texLoaded) throws Exception {
        // gate: 0 fbo off; 1 fbo, lowest is obj, no outline; 2 fbo, lowest is obj, outline; 3 fbo, lowest is another object, no outline
        fbo = gate != 0;
        outlineFlag = gate == 2;
        Object other = newObject(get(obj, OBJ, "sprite"));
        lowestN = gate == 3 ? other : obj;
        lowestW = gate == 3 ? other : obj;
        for (int i = 0; i < 4; i++) loaded[i] = texLoaded == null || ((texLoaded[0] >> i) & 1) != 0;
        ev.clear();
        Object info = call(obj, OBJ, "getRenderInfo", new Class<?>[]{int.class}, 0);
        set(info, "zombie.iso.fboRenderChunk.ObjectRenderInfo", "cutaway", false);
        set(info, "zombie.iso.fboRenderChunk.ObjectRenderInfo", "cutawayOutline", false);
        Method m = cls(IGS).getMethod("DoCutawayShader", cls(OBJ), cls(DIR), int.class, int.class, int.class, int.class, int.class,
            boolean.class, boolean.class, boolean.class, boolean.class, cls("zombie.iso.sprite.shapers.WallShaper"));
        m.invoke(self, obj, enumVal(DIR, dir), f[0], f[1], f[2], f[3], f[4], bw[0], bw[1], bw[2], bw[3], wallShaper);
        boolean cut = (Boolean) get(info, "zombie.iso.fboRenderChunk.ObjectRenderInfo", "cutaway");
        boolean ol = (Boolean) get(info, "zombie.iso.fboRenderChunk.ObjectRenderInfo", "cutawayOutline");
        return " cut=" + b(cut) + " ol=" + b(ol);
    }

    static String sprite(Object self, Object sprite, String dir, int[] f, int ts, int tw, int th, float toy, boolean hasTex, boolean texOk)
            throws Exception {
        fbo = false;
        tileScale = ts;
        loaded[0] = texOk;
        stubW = tw;
        stubH = th;
        stubOffY = toy;
        spriteTexture = hasTex ? good[0] : null;
        ev.clear();
        Method m = cls(IGS).getMethod("DoCutawayShaderSprite", cls(SPR), cls(DIR), int.class, int.class, int.class, int.class, int.class);
        String err = "";
        try {
            m.invoke(self, sprite, enumVal(DIR, dir), f[0], f[1], f[2], f[3], f[4]);
        } catch (java.lang.reflect.InvocationTargetException e) {
            err = " ; throws " + esc(String.valueOf(e.getCause()));
        }
        return err;
    }

    static String esc(String s) {
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c < 0x20 || c > 0x7e) sb.append((char) 92).append('u').append(String.format("%04x", (int) c));
            else sb.append(c);
        }
        return sb.toString();
    }
    static void line(String s) { out.append(s).append('\n'); }

    public static void main(String[] a) throws Throwable {
        System.out.print(run(a));
        System.out.flush();
        System.exit(0);
    }

    static String run(String[] a) throws Throwable {
        ClassLoader app = CutawayMaskProbe.class.getClassLoader();
        game = new ClassLoader(app) {
            @Override
            protected Class<?> loadClass(String name, boolean resolve) throws ClassNotFoundException {
                if (name.startsWith("java.") || name.startsWith("javax.") || name.startsWith("jdk.") || name.startsWith("sun.")
                        || name.equals("CutawayMaskProbe")) return super.loadClass(name, resolve);
                synchronized (getClassLoadingLock(name)) {
                    Class<?> done = findLoadedClass(name);
                    if (done != null) return done;
                    try (InputStream in = app.getResourceAsStream(name.replace('.', '/') + ".class")) {
                        if (in == null) return super.loadClass(name, resolve);
                        byte[] code = in.readAllBytes();
                        if (name.equals("zombie.iso.IsoGridSquare")) code = transform(code);
                        return defineClass(name, code, 0, code.length);
                    } catch (java.io.IOException e) {
                        throw new ClassNotFoundException(name, e);
                    }
                }
            }
        };
        Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        unsafe = (sun.misc.Unsafe) uf.get(null);

        // the real tile definitions (TileDefsProbe's sequence), loaded by the game's own classes
        java.io.PrintStream stdout = System.out;
        System.setOut(System.err);
        Object zfs = get(null, "zombie.ZomboidFileSystem", "instance");
        call(zfs, "zombie.ZomboidFileSystem", "setCacheDir", new Class<?>[]{String.class}, a[0]);
        call(zfs, "zombie.ZomboidFileSystem", "init", new Class<?>[0]);
        set(null, "zombie.network.GameServer", "server", true);
        Object world;
        try {
            world = cls("zombie.iso.IsoWorld").getConstructor().newInstance();
        } catch (Throwable t) {
            world = alloc("zombie.iso.IsoWorld");
        }
        sm = get(null, "zombie.iso.sprite.IsoSpriteManager", "instance");
        String[] files = {"tile_definitions/newtiledefinitions.tiles", "tile_definitions/tiledefinitions_erosion.tiles", "tile_definitions/tiledefinitions_overlays.tiles",
            "tile_definitions/tiledefinitions_b42chunkcaching.tiles", "tile_definitions/tiledefinitions_noiseworks.patch.tiles", "tile_definitions/jumbo_trees_big.tiles", "tile_definitions/jumbo_trees.tiles"};
        int[] nums = {1, 2, 4, 5, -1, 6, 8};
        Class<?> smc = cls("zombie.iso.sprite.IsoSpriteManager");
        for (int i = 0; i < files.length; i++) {
            String p = (String) call(zfs, "zombie.ZomboidFileSystem", "getMediaPath", new Class<?>[]{String.class}, files[i]);
            call(world, "zombie.iso.IsoWorld", "LoadTileDefinitionsPropertyStrings", new Class<?>[]{smc, String.class, int.class}, sm, p, nums[i]);
        }
        call(world, "zombie.iso.IsoWorld", "SetCustomPropertyValues", new Class<?>[0]);
        call(world, "zombie.iso.IsoWorld", "GenerateTilePropertyLookupTables", new Class<?>[0]);
        for (int i = 0; i < files.length; i++) {
            String p = (String) call(zfs, "zombie.ZomboidFileSystem", "getMediaPath", new Class<?>[]{String.class}, files[i]);
            call(world, "zombie.iso.IsoWorld", "LoadTileDefinitions", new Class<?>[]{smc, String.class, int.class}, sm, p, nums[i]);
        }
        call(world, "zombie.iso.IsoWorld", "registerFakeJumboTree", new Class<?>[]{smc, int.class}, sm, 7);
        set(null, "zombie.network.GameServer", "server", false);
        System.setOut(stdout);

        // extra property values (both sides add the same): shapes and hints no real sprite carries
        Object alias = get(null, "zombie.core.TilePropertyAliasMap", "instance");
        Map<?, ?> idOf = (Map<?, ?>) get(alias, "zombie.core.TilePropertyAliasMap", "propertyToId");
        List<?> plist = (List<?>) get(alias, "zombie.core.TilePropertyAliasMap", "properties");
        String[][] extra = {
            {"WindowShape", "0", "20", "21", "22", "-1", "abc", " 7 ", "", "+3"},
            {"CutawayHint", "Other", "doubledoorleft", "GarageDoorLeft "}};
        for (String[] e : extra) {
            Object tp = plist.get((Integer) idOf.get(e[0]));
            @SuppressWarnings("unchecked") List<String> vals = (List<String>) get(tp, "zombie.core.TilePropertyAliasMap$TileProperty", "possibleValues");
            @SuppressWarnings("unchecked") Map<String, Integer> idm = (Map<String, Integer>) get(tp, "zombie.core.TilePropertyAliasMap$TileProperty", "idMap");
            for (int i = 1; i < e.length; i++) {
                if (!idm.containsKey(e[i])) { vals.add(e[i]); idm.put(e[i], vals.size() - 1); }
            }
        }

        // stub textures
        for (int i = 0; i < 4; i++) {
            good[i] = alloc("zombie.core.textures.Texture");
            bad[i] = alloc("zombie.core.textures.Texture");
            texName.put(good[i], TEX[i]);
            texName.put(bad[i], TEX[i]);
            texId.put(good[i], 100 + i);
            texId.put(bad[i], -1);
        }
        wallShaper = alloc("zombie.iso.sprite.shapers.WallShaperWhole");
        set(wallShaper, "zombie.iso.sprite.shapers.WallShaper", "col", new int[4]);

        // real sprites, sorted by name
        @SuppressWarnings("unchecked") Map<String, Object> named = (Map<String, Object>) get(sm, "zombie.iso.sprite.IsoSpriteManager", "namedMap");
        List<String> names = new ArrayList<>(named.keySet());
        names.removeIf(n -> n == null);
        Collections.sort(names);
        // wall objects for the capability squares and the plain wall
        Object wallN = null, wallW = null;
        for (String n : names) {
            Object s = named.get(n);
            if (!tileType(s).equals("wall") || hasFlag(s, "WallSE") || hasProp(s, "CutawayHint") || hasProp(s, "WindowShape")
                    || hasProp(s, "GarageDoor")) continue;
            if (plainWall == null && hasFlag(s, "WallN") && (Boolean) get(s, SPR, "cutN")) { plainWall = s; wallN = s; }
            if (wallW == null && hasFlag(s, "WallW") && (Boolean) get(s, SPR, "cutW")) wallW = s;
            if (plainWall != null && wallW != null) break;
        }
        for (String n : names) {
            Object s = named.get(n);
            if (hasFlag(s, "WallSE")) { plainWallSE = s; break; }
        }
        line("plainwall " + sprName(plainWall) + " wallw " + sprName(wallW) + " wallse " + sprName(plainWallSE));

        selfYes = newSquare();
        selfNo = newSquare();
        sqNYes = newSquare();
        sqWYes = newSquare();
        sqNo = newSquare();
        addToSquare(selfYes, newObject(wallN));
        addToSquare(sqNYes, newObject(wallN));
        addToSquare(sqWYes, newObject(wallW));

        // the real (garage, hint, shape) combinations
        TreeMap<String, Object> tuples = new TreeMap<>();
        TreeMap<String, Integer> tupleCount = new TreeMap<>();
        for (String n : names) {
            Object s = named.get(n);
            String hint = prop(s, "CutawayHint"), shape = prop(s, "WindowShape");
            boolean g = hasProp(s, "GarageDoor");
            if (hint == null && shape == null && !g) continue;
            String key = "g" + b(g) + " h=" + (hint == null ? "-" : hint) + " s=" + (shape == null ? "-" : shape);
            tuples.putIfAbsent(key, s);
            tupleCount.merge(key, 1, Integer::sum);
        }
        for (var e : tuples.entrySet()) line("tuple " + e.getKey() + " " + sprName(e.getValue()) + " " + tupleCount.get(e.getKey()));

        // A: the north and west pass choice of a plain wall, every flag value and every neighbour capability
        for (String dir : new String[]{"NW", "SE"}) {
            Object obj = newObject(plainWall);
            for (int i = 0; i < 1024; i++) {
                int[] f = flagsOf(i);
                for (int k = 0; k < 32; k++) {
                    Object self = place(k);
                    shader(self, obj, dir, f, new boolean[4], 0, null);
                    line("A " + dir + " f=" + fl(f) + " c=" + k + " | " + events(true));
                }
            }
        }

        // B: every real (garage, hint, shape) object, doors and windows, the render gates
        for (var e : tuples.entrySet()) shaderObjectSweep("B", e.getKey(), e.getValue(), true);
        // B2: synthetic hints and shapes (real values are added to the alias map above)
        String[] hints = {null, "DoubleDoorLeft", "DoubleDoorRight", "DoubleWindowLeft", "DoubleWindowRight", "GarageDoorLeft",
            "GarageDoorMiddle", "GarageDoorRight", "Other", "doubledoorleft", "GarageDoorLeft "};
        String[] shapes = {null, "0", "1", "2", "5", "9", "10", "11", "17", "18", "19", "20", "21", "22", "-1", "abc", " 7 ", "", "+3", "16"};
        for (String h : hints) {
            for (String sh : shapes) {
                if (h != null && sh != null && !sh.equals("5") && !sh.equals("20")) continue;
                boolean g = h != null && h.startsWith("GarageDoor");
                Object s = newSprite("synthetic_wall");
                if (h != null) setProp(s, "CutawayHint", h);
                if (sh != null) setProp(s, "WindowShape", sh);
                if (g) setProp(s, "GarageDoor", "1");
                shaderObjectSweep("B2", "g" + b(g) + " h=" + h + " s=" + sh, s, false);
            }
        }

        // C: which of the four textures loaded
        {
            Object obj = newObject(plainWall);
            for (String dir : new String[]{"N", "W", "NW", "SE", "S"}) {
                for (int t = 0; t < 16; t++) {
                    Object self = place(31);
                    String x = shader(self, obj, dir, FLAGS_B[1], new boolean[]{true, true, true, true}, 1, new int[]{t});
                    line("C " + dir + " t=" + t + " | " + events(false) + " ;" + x);
                }
            }
        }

        // D1: the sprite version, a plain wall and a WallSE sprite, every flag value and capability (compact)
        for (int variant = 0; variant < 3; variant++) {
            Object spr = variant == 1 ? plainWallSE : plainWall;
            String dir = variant == 2 ? "SE" : "NW";
            for (int i = 0; i < 1024; i++) {
                int[] f = flagsOf(i);
                for (int k = 0; k < 32; k++) {
                    Object self = place(k);
                    String err = sprite(self, spr, dir, f, 2, variant == 1 ? 6 : 66, variant == 1 ? 196 : 226, 0.0F, true, true);
                    line("D1 " + variant + " " + dir + " f=" + fl(f) + " c=" + k + " | " + events(true) + err);
                }
            }
        }

        // D2: sprite names (the real special ones and synthetic ones), directions, texture sizes
        List<Object> sprites = new ArrayList<>();
        int[] other = {0, 0, 0};
        for (String n : names) {
            Object s = named.get(n);
            boolean pick = false;
            if (n.contains("fencing_01_11") || n.contains("carpentry_02_80") || n.contains("spiffos_01_71")) pick = true;
            else if (n.contains("location_community_medical") || n.contains("walls_exterior_roofs")) {
                int cat = n.contains("location_community_medical") ? 0 : 1;
                int id = Integer.MIN_VALUE;
                try { id = Integer.parseInt(n.substring(n.lastIndexOf('_') + 1)); } catch (NumberFormatException e) { }
                boolean special = cat == 0 ? (id == 45 || id == 46 || id == 47 || id == 147 || id == 148 || id == 149)
                    : (id == 4 || id == 17 || id == 28 || id == 41);
                if (special) pick = true;
                else if (other[cat] < 3) { other[cat]++; pick = true; }
            }
            if (pick) sprites.add(s);
        }
        String[] synth = {"location_community_medical_01_abc", "location_community_medical", "location_community_medical_",
            "walls_exterior_roofs_01_", "walls_exterior_roofs_01_4", "walls_exterior_roofs_01_28", "walls_exterior_roofs_03_28",
            "walls_exterior_roofs_01_17", "walls_exterior_roofs_01_41", "location_community_medical_01_45x", "fencing_01_110",
            "spiffos_01_71", "walls_exterior_roofs_01_+4", "walls_exterior_roofs_01_٤", "walls_exterior_roofs_01_99999999999",
            "walls_exterior_roofs_\n_17", "location_community_medical_01_-3", "plain_name"};
        for (String sn : synth) sprites.add(newSprite(sn));
        sprites.add(plainWall);
        sprites.add(plainWallSE);
        Object synthSE = newSprite("walls_exterior_roofs_01_4", "WallSE");
        sprites.add(synthSE);
        float[][] texs = {{66, 226, 0.0F}, {33, 113, 3.7F}};
        for (Object s : sprites) {
            for (String dir : new String[]{"N", "NW", "W", "SE", "S"}) {
                for (float[] tx : texs) {
                    for (int ts = 1; ts <= 2; ts++) {
                        for (int k : CAPS_B) {
                            Object self = place(k);
                            int[] f = FLAGS_B[1];
                            String err = sprite(self, s, dir, f, ts, (int) tx[0], (int) tx[1], tx[2], true, true);
                            line("D2 " + esc(sprName(s)) + " ws=" + b(hasFlag(s, "WallSE")) + " " + dir + " tex=" + (int) tx[0] + "x" + (int) tx[1] + "@"
                                + Float.floatToIntBits(tx[2]) + " ts=" + ts + " f=" + fl(f) + " c=" + k + " | " + events(false) + err);
                        }
                    }
                }
            }
        }
        // D3: the gates of the sprite version: no texture for the sprite, mask texture not loaded, Core.tileScale 0, negative offsets
        for (int g = 0; g < 4; g++) {
            Object self = place(31);
            String err = sprite(self, plainWall, "NW", FLAGS_B[1], g == 3 ? 0 : 2, 66, 226, 0.0F, g != 1, g != 2);
            line("D3 " + g + " | " + events(false) + err);
        }
        for (float oy : new float[]{-3.5F, -0.5F, 2.9F, 1.0E10F, Float.NaN}) {
            Object self = place(31);
            String err = sprite(self, plainWall, "NW", FLAGS_B[1], 2, 70, 230, oy, true, true);
            line("D4 " + Float.floatToIntBits(oy) + " | " + events(false) + err);
        }

        // E: hasCutawayCapableWallNorth / West over real squares: every pair of real sprite kinds (and garage door variants)
        String[] kf = {"WallN", "WallW", "WallNW", "DoorWallN", "DoorWallW", "WindowN", "WindowW", "WallSE"};
        TreeMap<String, Object> kinds = new TreeMap<>();
        for (String n : names) {
            Object s = named.get(n);
            StringBuilder k = new StringBuilder();
            for (String f : kf) k.append(hasFlag(s, f) ? f : "").append('/');
            k.append((Boolean) get(s, SPR, "cutN") ? "cutN" : "-").append('/').append((Boolean) get(s, SPR, "cutW") ? "cutW" : "-");
            String g = prop(s, "GarageDoor");
            k.append("/g=").append(g == null ? "-" : g);
            kinds.putIfAbsent(k.toString(), s);
        }
        List<String> itemName = new ArrayList<>();
        List<Object[]> itemObj = new ArrayList<>();   // {sprite, variant string}
        for (var e : kinds.entrySet()) {
            boolean garage = !e.getKey().endsWith("g=-");
            itemName.add(e.getKey() + "#obj");
            itemObj.add(new Object[]{e.getValue(), "obj"});
            if (garage) {
                for (String v : new String[]{"door", "thump"}) {
                    for (int north = 0; north < 2; north++) {
                        for (int open = 0; open < 2; open++) {
                            itemName.add(e.getKey() + "#" + v + " n" + north + " o" + open);
                            itemObj.add(new Object[]{e.getValue(), v + " " + north + " " + open});
                        }
                    }
                }
            }
        }
        line("kinds " + kinds.size() + " items " + itemName.size());
        capLine("E null", null, null);
        capLine("E empty", new int[0], itemObj);
        for (int i = 0; i < itemName.size(); i++) {
            capLine("E " + itemName.get(i), new int[]{i}, itemObj);
            for (int j = i; j < itemName.size(); j++) capLine("E " + itemName.get(i) + " + " + itemName.get(j), new int[]{i, j}, itemObj);
        }

        // F: calculateCutawayOutlineAlpha: a window on the edge, the other edge, none
        float[] targets = {0.0F, 0.05F, 0.1F, 0.17F, 0.25F, 0.3F, 0.5F, 0.75F, 1.0F, 1.5F, -0.1F, 0.325F};
        Class<?> fdir = cls("zombie.iso.objects.GridSquareEdgeFacingDirection");
        for (String win : new String[]{"none", "ns", "ew"}) {
            for (float t : targets) {
                for (String ask : new String[]{"NORTH_SOUTH", "EAST_WEST"}) {
                    Object sq = newSquare();
                    if (!win.equals("none")) {
                        Object w = alloc("zombie.iso.objects.IsoWindow");
                        set(w, "zombie.iso.objects.IsoWindow", "north", win.equals("ns"));
                        Object info = java.lang.reflect.Array.newInstance(cls("zombie.iso.fboRenderChunk.ObjectRenderInfo"), 4);
                        set(w, OBJ, "renderInfo", info);
                        Object ri = call(w, OBJ, "getRenderInfo", new Class<?>[]{int.class}, 0);
                        set(ri, "zombie.iso.fboRenderChunk.ObjectRenderInfo", "targetAlpha", t);
                        ((List<Object>) get(sq, IGS, "specialObjects")).add(w);
                    }
                    float r = (Float) call(sq, IGS, "calculateCutawayOutlineAlpha", new Class<?>[]{int.class, fdir}, 0, enumVal(fdir.getName(), ask));
                    line("F win=" + win + " t=" + Float.floatToIntBits(t) + " ask=" + ask + " | " + Float.floatToIntBits(r));
                }
            }
        }
        // the rewrite really replaced every call it should have
        System.err.println("rewrites " + used.size() + " " + used);
        return out.toString();
    }

    static void capLine(String desc, int[] idx, List<Object[]> items) throws Exception {
        if (idx == null) {
            Object[] r = capOf(null);
            line(desc + " | N=" + r[0] + " W=" + r[1]);
            return;
        }
        Object sq = newSquare();
        for (int i : idx) {
            Object[] it = items.get(i);
            Object sprite = it[0];
            String v = (String) it[1];
            Object o;
            if (v.equals("obj")) o = newObject(sprite);
            else {
                String[] p = v.split(" ");
                o = alloc(p[0].equals("door") ? "zombie.iso.objects.IsoDoor" : "zombie.iso.objects.IsoThumpable");
                String c = p[0].equals("door") ? "zombie.iso.objects.IsoDoor" : "zombie.iso.objects.IsoThumpable";
                set(o, OBJ, "sprite", sprite);
                set(o, c, "north", p[1].equals("1"));
                set(o, c, "open", p[2].equals("1"));
            }
            addToSquare(sq, o);
        }
        Object[] r = capOf(sq);
        line(desc + " | N=" + r[0] + " W=" + r[1]);
    }

    static Object[] capOf(Object sq) throws Exception {
        Object[] r = new Object[2];
        String[] fn = {"hasCutawayCapableWallNorth", "hasCutawayCapableWallWest"};
        for (int i = 0; i < 2; i++) {
            try {
                r[i] = call(null, IGS, fn[i], new Class<?>[]{cls(IGS)}, sq);
            } catch (java.lang.reflect.InvocationTargetException e) {
                r[i] = "throws " + e.getCause();
            }
        }
        return r;
    }

    /** B / B2: one object, doors and windows per call direction, four render gates, two flag sets, two capability sets. */
    static void shaderObjectSweep(String tag, String key, Object sprite, boolean full) throws Exception {
        Object obj = newObject(sprite);
        String[] dirs = {"N", "W", "NW"};
        for (String dir : dirs) {
            int combos = dir.equals("NW") ? 16 : 4;
            for (int c = 0; c < combos; c++) {
                boolean[] bw = new boolean[4];   // doorN, doorW, windowN, windowW
                if (dir.equals("N")) { bw[0] = (c & 1) != 0; bw[2] = (c & 2) != 0; }
                else if (dir.equals("W")) { bw[1] = (c & 1) != 0; bw[3] = (c & 2) != 0; }
                else { bw[0] = (c & 1) != 0; bw[1] = (c & 2) != 0; bw[2] = (c & 4) != 0; bw[3] = (c & 8) != 0; }
                for (int gate = 0; gate < (full ? 4 : 2); gate++) {
                    for (int fi = full ? 0 : 1; fi < 2; fi++) {
                        for (int ci = full ? 0 : 1; ci < 2; ci++) {
                            Object self = place(CAPS_B[ci]);
                            String x = shader(self, obj, dir, FLAGS_B[fi], bw, gate, null);
                            line(tag + " " + dir + " o=" + key + " bw=" + b(bw[0]) + b(bw[1]) + b(bw[2]) + b(bw[3]) + " g=" + gate
                                + " f=" + fl(FLAGS_B[fi]) + " c=" + CAPS_B[ci] + " | " + events(false) + " ;" + x);
                        }
                    }
                }
            }
        }
    }
}
