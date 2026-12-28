import java.io.PrintStream;
import java.util.ArrayList;
import java.util.List;
import zombie.GameWindow;
import zombie.Lua.LuaManager;
import zombie.ZomboidFileSystem;
import zombie.asset.AssetManagers;
import zombie.core.Core;
import zombie.ui.UIElement;
import zombie.ui.UIElementInterface;

/** Oracle probe (tools/oracle.sh luagame): what the ORIGINAL client runs on its way to the main menu, in its order,
 * with every step a run without a window or sound can do, then luaboot's LoadDirBase, ZomboidGlobals and boot events
 * and report. The client is the one `-nosound` starts (Core.soundDisabled: the Dummy sound managers, no FMOD); a step
 * that needs the window, OpenGL, Steam, the network or a native library the scripts do not see is left out (the list
 * is in docs/COMPATIBILITY.md). The probe runs with GlChecksAgent (tools/oracle.sh): a GL call the Lua reaches throws
 * LWJGL's "No GLCapabilities instance set" IllegalStateException instead of aborting the JVM. Steps, in the order of
 * the original's code:
 *   MainScreenState.main      RandStandard/RandLua.init, Bullet.init (ScriptManager.Load's vehicles call it),
 *                             the `-nosound` argument, InitDisplay's language option (no options.ini on a fresh
 *                             cache: from user.language), the asset managers
 *   GameWindow.mainThreadInit DebugOptions.init, GameProfiler.init, the Dummy sound managers and bank,
 *                             VoiceManager.loadConfig, ZomboidFileSystem.init
 *   GameWindow.init           initFonts (TextManager.Init), the mods (resetModFolders, resetDefaultModsForNewRelease,
 *                             loadMods("default"), loadModPackFiles), Languages.init, Translator.language = null,
 *                             initFonts, Translator.loadFiles, LuaManager.init
 *   GameWindow.initShared     the UI texture packs and their lookup, IsoCursor, IsoReticle, PerkFactory.init,
 *                             CustomPerks, CustomSandboxOptions, ModRegistries, ScriptManager.Load, SpriteModelManager,
 *                             ClothingDecals, BeardStyles, HairStyles, OutfitManager, VoiceStyles, RandStandard/RandLua,
 *                             Mouse.initCustomCursor, TileGeometryManager, TileDepthTextureAssignmentManager,
 *                             SeamManager, SeatingManager, GameInput.initControllers; after initShared's
 *                             RandStandard/RandLua.init both get a fixed seed (see seed)
 *   GameWindow.init           LoadDirBase (shared, client), then LuaBootProbe's events (ZomboidGlobals.Load,
 *                             OnLoadSoundBanks, GameWindow.enter's steps (see enter) and OnGameBoot,
 *                             OnGameStateEnter + TermsOfServiceState.enter's rest, OnMainMenuEnter)
 * A step that throws stops the probe (exit 1): every step listed runs headless. Output: LuaLoadEnvProbe's report,
 * LuaBootProbe's lines, then the UI the scripts built:
 *   UI <list> <i> <element>    each element of UIManager's pending lists (toAdd, toRemove: UIManager.update moves
 *                              them into UI, and no frame runs here), then its controls depth first as
 *                              UICHILD <depth> <element>; an element is its fields x y width height (raw bits)
 *                              visible anchors(T L R B) alwaysOnTop capture scrollChildren scrollWithParent yScroll
 *                              scrollHeight consumeMouseEvents wantKeyEvents wantExtraMouseEvents forceCursorVisible
 *                              and its table (as the report prints values; a table not printed yet is dumped as
 *                              UITABLE ...)
 * Args: <scratch cache dir> <dir>... ; run from the game root. */
public class LuaGameProbe {
    interface Step { void run() throws Throwable; }

    static void step(String name, Step s) throws Exception {
        try {
            s.run();
            System.err.println("LUAGAME step " + name);
        } catch (Throwable e) {
            System.err.println("LUAGAME step " + name + " FAILED");
            e.printStackTrace();
            System.exit(1);
        }
    }

    static void init(String[] a) throws Exception {
        // MainScreenState.main
        ZomboidFileSystem.instance.setCacheDir(a[0]);
        step("Bullet.init", () -> zombie.core.physics.Bullet.init());
        Core.soundDisabled = true;
        // InitDisplay with no options.ini (a fresh cache): loadOptions' initOptionsINI asks GLFW for the display modes
        // (no window here), then the language option comes from user.language
        step("InitDisplay language", () -> Core.getInstance().setOptionLanguageName(System.getProperty("user.language").toUpperCase()));
        // Display.create's Keyboard.create = initKeyNames (the KEY_* field names; the GLFW key-name branch needs a window)
        step("Keyboard.create", () -> org.lwjglx.input.Keyboard.create());
        step("asset managers", () -> {
            AssetManagers am = GameWindow.assetManagers;
            zombie.core.skinnedmodel.model.AiSceneAssetManager.instance.create(zombie.core.skinnedmodel.model.AiSceneAsset.ASSET_TYPE, am);
            zombie.core.textures.AnimatedTextureIDAssetManager.instance.create(zombie.core.textures.AnimatedTextureID.ASSET_TYPE, am);
            zombie.core.skinnedmodel.model.AnimationAssetManager.instance.create(zombie.core.skinnedmodel.model.AnimationAsset.ASSET_TYPE, am);
            zombie.core.skinnedmodel.advancedanimation.AnimNodeAssetManager.instance.create(zombie.core.skinnedmodel.advancedanimation.AnimNodeAsset.ASSET_TYPE, am);
            zombie.core.skinnedmodel.population.ClothingItemAssetManager.instance.create(zombie.core.skinnedmodel.population.ClothingItem.ASSET_TYPE, am);
            zombie.core.skinnedmodel.model.MeshAssetManager.instance.create(zombie.core.skinnedmodel.model.ModelMesh.ASSET_TYPE, am);
            zombie.core.skinnedmodel.model.ModelAssetManager.instance.create(zombie.core.skinnedmodel.model.Model.ASSET_TYPE, am);
            zombie.core.textures.NinePatchTextureAssetManager.instance.create(zombie.core.textures.NinePatchTexture.ASSET_TYPE, am);
            zombie.core.physics.PhysicsShapeAssetManager.instance.create(zombie.core.physics.PhysicsShape.ASSET_TYPE, am);
            zombie.core.textures.TextureIDAssetManager.instance.create(zombie.core.textures.TextureID.ASSET_TYPE, am);
            zombie.core.textures.TextureAssetManager.instance.create(zombie.core.textures.Texture.ASSET_TYPE, am);
            zombie.worldMap.WorldMapDataAssetManager.instance.create(zombie.worldMap.WorldMapData.ASSET_TYPE, am);
        });
        // GameWindow.mainThreadInit (FMODManager.init is skipped by -nosound)
        step("DebugOptions.init", () -> zombie.debug.DebugOptions.instance.init());
        step("GameProfiler.init", () -> zombie.GameProfiler.init());
        step("Dummy sound", () -> {
            zombie.SoundManager.instance = new zombie.DummySoundManager();
            zombie.AmbientStreamManager.instance = new zombie.DummyAmbientStreamManager();
            zombie.audio.BaseSoundBank.instance = new zombie.audio.DummySoundBank();
        });
        step("VoiceManager.loadConfig", () -> zombie.core.raknet.VoiceManager.instance.loadConfig());
        step("ZomboidFileSystem.init", () -> ZomboidFileSystem.instance.init());
        // GameWindow.init
        step("initFonts", () -> zombie.ui.TextManager.instance.Init());
        step("resetModFolders", () -> ZomboidFileSystem.instance.resetModFolders());
        step("resetDefaultModsForNewRelease", () -> ZomboidFileSystem.instance.resetDefaultModsForNewRelease("42_00"));
        step("loadMods", () -> ZomboidFileSystem.instance.loadMods("default"));
        step("loadModPackFiles", () -> ZomboidFileSystem.instance.loadModPackFiles());
        step("Languages.init", () -> zombie.core.Languages.instance.init());
        zombie.core.Translator.language = null;
        step("initFonts", () -> zombie.ui.TextManager.instance.Init());
        step("Translator.loadFiles", () -> zombie.core.Translator.loadFiles());
        step("LuaManager.init", () -> LuaLoadEnvProbe.luaInit());
        // GameWindow.initShared
        zombie.core.textures.TexturePackPage.ignoreWorldItemTextures = true;
        for (String p : new String[]{"UI", "UI2", "IconsMoveables", "RadioIcons", "ApComUI", "Mechanics", "WeatherFx"})
            step("LoadTexturePack " + p, () -> GameWindow.LoadTexturePack(p, 2));
        step("setTexturePackLookup", () -> GameWindow.setTexturePackLookup());
        step("IsoCursor.getInstance", () -> zombie.iso.sprite.IsoCursor.getInstance());
        step("IsoReticle.initInstances", () -> zombie.iso.sprite.IsoReticle.initInstances());
        step("MainScreenState.preloadBackgroundTextures", () -> zombie.gameStates.MainScreenState.preloadBackgroundTextures());
        step("PerkFactory.init", () -> zombie.characters.skills.PerkFactory.init());
        step("CustomPerks.init", () -> zombie.characters.skills.CustomPerks.instance.init());
        step("CustomPerks.initLua", () -> zombie.characters.skills.CustomPerks.instance.initLua());
        step("CustomSandboxOptions.init", () -> zombie.sandbox.CustomSandboxOptions.instance.init());
        step("CustomSandboxOptions.initInstance", () -> zombie.sandbox.CustomSandboxOptions.instance.initInstance(zombie.SandboxOptions.instance));
        step("ModRegistries.init", () -> zombie.scripting.objects.ModRegistries.init());
        step("ScriptManager.Load", () -> zombie.scripting.ScriptManager.instance.Load());
        step("SpriteModelManager.init", () -> zombie.spriteModel.SpriteModelManager.getInstance().init());
        step("ClothingDecals.init", () -> zombie.core.skinnedmodel.population.ClothingDecals.init());
        step("BeardStyles.init", () -> zombie.core.skinnedmodel.population.BeardStyles.init());
        step("HairStyles.init", () -> zombie.core.skinnedmodel.population.HairStyles.init());
        step("OutfitManager.init", () -> zombie.core.skinnedmodel.population.OutfitManager.init());
        step("VoiceStyles.init", () -> zombie.core.skinnedmodel.population.VoiceStyles.init());
        seed();
        zombie.core.textures.TexturePackPage.ignoreWorldItemTextures = false;
        step("Mouse.initCustomCursor", () -> zombie.input.Mouse.initCustomCursor());
        step("TileGeometryManager.init", () -> zombie.tileDepth.TileGeometryManager.getInstance().init());
        step("TileDepthTextureAssignmentManager.init", () -> zombie.tileDepth.TileDepthTextureAssignmentManager.getInstance().init());
        step("SeamManager.init", () -> zombie.seams.SeamManager.getInstance().init());
        step("SeatingManager.init", () -> zombie.seating.SeatingManager.getInstance().init());
        step("GameInput.initControllers", () -> GameWindow.GameInput.initControllers());
        // GameWindow.init: LuaManager.LoadDirBase() is initChecksum (nothing for a client not connected) and these
        LuaManager.initChecksum();
        LuaLoadEnvProbe.loadDirs(a);
    }

    /** The seeds RandStandard and RandLua get from their last init (initShared's): the original's come from
     * SecureRandom (PZSeedGenerator), so the probe gives both generators the same CellularAutomatonRNG with a fixed
     * seed instead, which the port uses too (zombie/game_window.rs). Nothing draws between initShared's init and
     * here. */
    static final byte[] RAND_STANDARD_SEED = {0, 0, 0, 1}, RAND_LUA_SEED = {0, 0, 0, 2};

    static void seed() throws Exception {
        java.lang.reflect.Field rf = zombie.core.random.RandAbstract.class.getDeclaredField("rand");
        rf.setAccessible(true);
        rf.set(zombie.core.random.RandStandard.INSTANCE, new org.uncommons.maths.random.CellularAutomatonRNG(RAND_STANDARD_SEED));
        rf.set(zombie.core.random.RandLua.INSTANCE, new org.uncommons.maths.random.CellularAutomatonRNG(RAND_LUA_SEED));
    }

    /** GameWindow.enter before its OnGameBoot: the tile texture packs (texture2x is on by default, so the 2x ones),
     * their lookup and the textures it checks, TileSeamManager, VoiceManager.InitVMClient (nothing with -nosound).
     * ModelManager.create and TileDepthTextureManager.init abort the JVM without OpenGL (exit 134), and
     * TileDepthMapManager.init needs the latter's textures: left out. */
    static void enter() throws Exception {
        // 42.23: Core.tileScale is a constant 2 (the Texture2x option is gone)
        step("IsoCamera.init", () -> zombie.iso.IsoCamera.init());
        int flags = (zombie.core.textures.TextureID.useCompression ? 4 : 0) | 64;
        for (String p : new String[]{"Tiles2x", "Overlays2x", "JumboTrees2x", "JumboTreesBigs2x"})
            step("LoadTexturePack " + p, () -> GameWindow.LoadTexturePack(p, flags));
        step("LoadTexturePack Tiles2x.floor", () -> GameWindow.LoadTexturePack("Tiles2x.floor", flags & -5));
        step("LoadTexturePack B42ChunkCaching2x", () -> GameWindow.LoadTexturePack("B42ChunkCaching2x", flags));
        step("LoadTexturePack B42ChunkCaching2x.floor", () -> GameWindow.LoadTexturePack("B42ChunkCaching2x.floor", flags & -5));
        step("LoadTexturePack Clock2x", () -> GameWindow.LoadTexturePack("Clock2x", flags));
        step("setTexturePackLookup", () -> GameWindow.setTexturePackLookup());
        step("clock textures", () -> {
            for (int i = 0; i < 4; i++) zombie.core.textures.Texture.getSharedTexture("animated_clock_01_" + i);
            if (zombie.core.textures.Texture.getSharedTexture("TileIndieStoneTentFrontLeft") == null) throw new RuntimeException("no tent");
        });
        step("TileSeamManager.init", () -> zombie.tileDepth.TileSeamManager.instance.init());
        step("VoiceManager.InitVMClient", () -> zombie.core.raknet.VoiceManager.instance.InitVMClient());
    }

    static String bits(float f) { return Integer.toHexString(Float.floatToRawIntBits(f)); }
    static String bits(double d) { return Long.toHexString(Double.doubleToRawLongBits(d)); }
    static String flag(boolean b) { return b ? "1" : "0"; }

    static void element(StringBuilder sb, String prefix, String path, UIElementInterface ei) throws Exception {
        sb.append(prefix);
        if (!(ei instanceof UIElement e)) {
            sb.append(' ').append(ei.getClass().getName()).append('\n');
            return;
        }
        sb.append(' ').append(bits(e.x)).append(' ').append(bits(e.y)).append(' ').append(bits(e.width)).append(' ').append(bits(e.height))
            .append(' ').append(flag(e.visible)).append(' ').append(flag(e.anchorTop)).append(flag(e.anchorLeft)).append(flag(e.anchorRight)).append(flag(e.anchorBottom))
            .append(' ').append(flag(e.alwaysOnTop)).append(' ').append(flag(e.capture)).append(' ').append(flag(e.scrollChildren)).append(' ').append(flag(e.scrollWithParent))
            .append(' ').append(bits((Double) LuaLoadEnvProbe.field(e, UIElement.class, "yScroll"))).append(' ').append(LuaLoadEnvProbe.field(e, UIElement.class, "scrollHeight"))
            .append(' ').append(flag((Boolean) LuaLoadEnvProbe.field(e, UIElement.class, "consumeMouseEvents")))
            .append(flag((Boolean) LuaLoadEnvProbe.field(e, UIElement.class, "wantKeyEvents")))
            .append(flag((Boolean) LuaLoadEnvProbe.field(e, UIElement.class, "wantExtraMouseEvents")))
            .append(flag((Boolean) LuaLoadEnvProbe.field(e, UIElement.class, "forceCursorVisible")))
            .append(' ').append(LuaLoadEnvProbe.value(e.table)).append('\n');
        // a table seen for the first time: its contents
        LuaLoadEnvProbe.dump("UITABLE " + path, e.table);
    }

    static void tree(StringBuilder sb, String path, UIElement e, int depth) throws Exception {
        for (int i = 0; i < e.controls.size(); i++) {
            String p = path + "." + i;
            element(sb, "UICHILD " + depth + " " + p, p, e.controls.get(i));
            tree(sb, p, e.controls.get(i), depth + 1);
        }
    }

    /** Keyboard's tables after initKeyNames: KEYNAME per non-null index, then KEYMAP sorted by name. */
    @SuppressWarnings("unchecked")
    static void keyNames() throws Exception {
        StringBuilder sb = LuaLoadEnvProbe.sb;
        String[] names = (String[]) LuaLoadEnvProbe.field(null, org.lwjglx.input.Keyboard.class, "keyName");
        for (int i = 0; i < names.length; i++) if (names[i] != null) sb.append("KEYNAME ").append(i).append(' ').append(names[i]).append('\n');
        java.util.Map<String, Integer> map = (java.util.Map<String, Integer>) LuaLoadEnvProbe.field(null, org.lwjglx.input.Keyboard.class, "keyMap");
        for (String k : new java.util.TreeSet<>(map.keySet())) sb.append("KEYMAP ").append(k).append(' ').append(map.get(k)).append('\n');
    }

    @SuppressWarnings("unchecked")
    static void ui(String list) throws Exception {
        StringBuilder sb = LuaLoadEnvProbe.sb;
        List<UIElementInterface> l = (List<UIElementInterface>) LuaLoadEnvProbe.field(null, zombie.ui.UIManager.class, list);
        for (int i = 0; i < l.size(); i++) {
            String p = list + "[" + i + "]";
            element(sb, "UI " + list + " " + i, p, l.get(i));
            if (l.get(i) instanceof UIElement e) tree(sb, p, e, 1);
        }
    }

    /** luagame's clock, a probe input pz-dump luagame applies the same way. The
     * menu reads the wall clock through Lua's `Calendar.getInstance()` (MapSpawnSelect:create's save name, formatted by
     * a SimpleDateFormat in the JVM's default zone); both sides run seconds apart, so the probe makes the default zone
     * UTC and `getInstance` in the global class table `PZCalendar` (the same table as `Calendar`) a function that
     * returns `new PZCalendar(c)` for a GregorianCalendar in UTC at CLOCK. */
    static final long CLOCK = 1764163925123L;

    /** A named class (a lambda's class name carries an address the dump would print). */
    static final class FixedCalendar implements se.krka.kahlua.vm.JavaFunction {
        @Override
        public int call(se.krka.kahlua.vm.LuaCallFrame cf, int n) {
            java.util.GregorianCalendar c = new java.util.GregorianCalendar(java.util.TimeZone.getTimeZone("UTC"));
            c.setTimeInMillis(CLOCK);
            cf.push(new zombie.util.PZCalendar(c));
            return 1;
        }
    }

    static void clock() {
        java.util.TimeZone.setDefault(java.util.TimeZone.getTimeZone("UTC"));
        ((se.krka.kahlua.vm.KahluaTable) LuaManager.env.rawget("PZCalendar")).rawset("getInstance", new FixedCalendar());
    }

    static String col(Object o) {
        if (!(o instanceof zombie.core.ImmutableColor c)) return "null";
        return bits(c.r) + "," + bits(c.g) + "," + bits(c.b) + "," + bits(c.a);
    }

    /** VISUAL: the main menu descriptor's HumanVisual fields the lazy getters fill (read as fields, no getter runs)
     * and OutfitRNG's seed, so the values UI3DModel.setSurvivorDesc drew are compared. */
    static void visual() throws Exception {
        Object ms = LuaManager.env.rawget("MainScreen");
        Object inst = ms instanceof se.krka.kahlua.vm.KahluaTable t ? t.rawget("instance") : null;
        Object d = inst instanceof se.krka.kahlua.vm.KahluaTable t ? t.rawget("desc") : null;
        StringBuilder sb = LuaLoadEnvProbe.sb;
        if (!(d instanceof zombie.characters.SurvivorDesc desc)) {
            sb.append("VISUAL none\n");
            return;
        }
        Class<?> hv = zombie.core.skinnedmodel.visual.HumanVisual.class;
        Object v = desc.getHumanVisual();
        sb.append("VISUAL ").append(LuaLoadEnvProbe.field(v, hv, "hairModel"))
            .append(' ').append(LuaLoadEnvProbe.field(v, hv, "beardModel"))
            .append(' ').append(col(LuaLoadEnvProbe.field(v, hv, "hairColor")))
            .append(' ').append(col(LuaLoadEnvProbe.field(v, hv, "beardColor")))
            .append(' ').append(col(LuaLoadEnvProbe.field(v, hv, "naturalHairColor")))
            .append(' ').append(col(LuaLoadEnvProbe.field(v, hv, "naturalBeardColor")))
            .append(' ').append(LuaLoadEnvProbe.field(v, hv, "skinTexture"))
            .append(' ').append(LuaLoadEnvProbe.field(v, hv, "skinTextureName"))
            .append(' ').append(zombie.core.skinnedmodel.population.OutfitRNG.getSeed()).append('\n');
    }

    public static void main(String[] a) throws Exception {
        PrintStream out = new PrintStream(new java.io.FileOutputStream(java.io.FileDescriptor.out), false, "UTF-8");
        System.setOut(System.err);
        init(a);
        clock();
        zombie.gameStates.TermsOfServiceState tos = LuaBootProbe.events(LuaGameProbe::enter);
        LuaLoadEnvProbe.report();
        LuaBootProbe.report(tos);
        keyNames();
        ui("toAdd");
        ui("toRemove");
        ui("UI");
        visual();
        out.print(LuaLoadEnvProbe.sb);
        out.flush();
        Runtime.getRuntime().halt(0);
    }
}
