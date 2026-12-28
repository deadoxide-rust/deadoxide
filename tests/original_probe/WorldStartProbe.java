import java.io.PrintStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.List;
import java.util.Map;
import java.util.TreeSet;
import zombie.GameTime;
import zombie.SandboxOptions;
import zombie.core.Core;
import zombie.core.random.RandStandard;
import zombie.erosion.season.ErosionIceQueen;
import zombie.iso.CellLoader;
import zombie.iso.IsoCell;
import zombie.iso.IsoObject;
import zombie.iso.IsoWorld;
import zombie.iso.objects.IsoTree;
import zombie.iso.objects.ObjectRenderEffects;
import zombie.iso.objects.RenderEffectType;
import zombie.iso.sprite.IsoSprite;
import zombie.iso.sprite.IsoSpriteManager;
import zombie.iso.weather.ClimateManager;
import zombie.iso.weather.fog.ImprovedFog;
import zombie.iso.weather.fx.SteppedUpdateFloat;
import zombie.iso.weather.fx.WeatherFxMask;

/**
 * worldstart: the singletons IsoWorld.init starts, on ForageInitProbe's world: the window sprites of
 * loadedTileDefinitions, a new ClimateManager (its OnClimateManagerInit handler is the game's Lua) with GameTime.load and
 * init, postCellLoadSetSnow, ImprovedFog.init, WeatherFxMask.init, ObjectRenderEffects.init and 600 frames of its effects.
 */
public final class WorldStartProbe {
    static final Class<ObjectRenderEffects> FX = ObjectRenderEffects.class;

    static void set(Object o, Class<?> c, String name, Object v) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        f.set(o, v);
    }

    static Object make(Class<?> c) throws Exception {
        Field unsafe = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        unsafe.setAccessible(true);
        return ((sun.misc.Unsafe) unsafe.get(null)).allocateInstance(c);
    }

    static void windows(PrintStream out, String name, Map<IsoSprite, IsoSprite> map) {
        var lines = new TreeSet<String>();
        for (var e : map.entrySet()) lines.add(e.getKey().getName() + ">" + e.getValue().getName());
        out.println(name + " " + lines.size() + " " + lines);
    }

    static void snow(PrintStream out, ClimateManager cm) throws Exception {
        IsoCell cell = (IsoCell) make(IsoCell.class);
        IsoWorld.instance.currentCell = cell;
        for (boolean enabled : new boolean[] {true, false}) for (boolean winter : new boolean[] {false, true})
            for (float frac : new float[] {0.0F, 0.2F, 0.37F, 0.999F, 0.1F}) {
                SandboxOptions.instance.enableSnowOnGround.setValue(enabled);
                set(cm, ClimateManager.class, "canDoWinterSprites", winter);
                set(cm, ClimateManager.class, "snowFracNow", frac);
                cm.postCellLoadSetSnow();
                int n = 0;
                for (IsoSprite s : IsoSpriteManager.instance.namedMap.values())
                    if (NewWorldStateProbe.get(s, "snowSprite") != null) n++;
                out.println("SNOW " + enabled + " " + winter + " " + frac + " target=" + cell.getSnowTarget() + " queen="
                    + ErosionIceQueen.instance.isSnow() + " sprites=" + n);
            }
    }

    static String at(ObjectRenderEffects e) {
        return e.x1 + "," + e.y1 + "," + e.x2 + "," + e.y2 + "," + e.x3 + "," + e.y3 + "," + e.x4 + "," + e.y4;
    }

    static void effects(PrintStream out, ClimateManager cm) throws Exception {
        ObjectRenderEffects.init();
        GameTime gt = GameTime.getInstance();
        set(gt, GameTime.class, "multiplier", 1.0F);
        set(gt, GameTime.class, "fpsMultiplier", 1.25F);
        out.println("MULTIPLIER " + gt.getMultiplier());
        ForageInitProbe.seed(RandStandard.INSTANCE, 5);
        Core core = Core.getInstance();
        core.setOptionDoWindSpriteEffects(true);
        core.setOptionDoDoorSpriteEffects(true);
        IsoTree tree = (IsoTree) make(IsoTree.class);
        tree.size = 5;
        set(tree, IsoObject.class, "windRenderEffects", ObjectRenderEffects.getNextWindEffect(2, true));
        for (int type = 0; type < 5; type++) out.println("NEXT " + type + " " + (ObjectRenderEffects.getNextWindEffect(type, false) != null));
        float[] winds = {0.03F, 0.3F, 0.6F, 0.95F};
        for (int frame = 0; frame < 600; frame++) {
            set(null, ClimateManager.class, "windTickFinal", (double) winds[frame / 150]);
            set(cm.getClimateFloat(ClimateManager.FLOAT_WIND_ANGLE_INTENSITY), ClimateManager.ClimateFloat.class, "finalValue",
                frame / 100 % 2 == 0 ? -0.5F : 0.5F);
            core.setOptionDoWindSpriteEffects(frame < 450 || frame > 500);
            core.setOptionDoDoorSpriteEffects(frame < 200);
            if (frame % 110 == 10)
                out.println("DOOR " + frame + " " + (ObjectRenderEffects.getNew(null, RenderEffectType.Hit_Door, false) != null));
            if (frame % 130 == 20 || frame == 40)
                set(tree, IsoObject.class, "objectRenderEffects", ObjectRenderEffects.getNew(tree, RenderEffectType.Vegetation_Rustle, true));
            if (frame % 170 == 60)
                set(tree, IsoObject.class, "objectRenderEffects", ObjectRenderEffects.getNew(tree, RenderEffectType.Hit_Tree_Shudder, true));
            if (frame % 90 == 80) ObjectRenderEffects.getNew(null, RenderEffectType.Vegetation_Rustle, false);
            ObjectRenderEffects.updateStatic();
            if (frame % 5 != 0) continue;
            var plants = (ObjectRenderEffects[][]) NewWorldStateProbe.get(FX, "WIND_EFFECTS");
            var trees = (ObjectRenderEffects[][]) NewWorldStateProbe.get(FX, "WIND_EFFECTS_TREES");
            out.println("F " + frame + " rand=" + ClimateProbe.g(RandStandard.INSTANCE, "id") + " tree=" + (tree.getObjectRenderEffects() != null));
            for (int id = 0; id < 3; id++) out.println(" W " + at(plants[id][frame % 15]) + " | " + at(trees[id][frame % 15]));
            for (Object e : (List<?>) NewWorldStateProbe.get(FX, "DYNAMIC_EFFECTS")) out.println(" D " + at((ObjectRenderEffects) e));
        }
    }

    static void fog(PrintStream out, ClimateManager cm, float fog) throws Exception {
        set(cm.getClimateFloat(ClimateManager.FLOAT_FOG_INTENSITY), ClimateManager.ClimateFloat.class, "finalValue", fog);
        ImprovedFog.init();
        SteppedUpdateFloat f = (SteppedUpdateFloat) NewWorldStateProbe.get(ImprovedFog.class, "fogIntensity");
        out.println("FOG " + fog + " " + f.value() + " " + f.getTarget() + " " + NewWorldStateProbe.get(ImprovedFog.class, "baseAlpha"));
    }

    static void masks(PrintStream out) throws Exception {
        WeatherFxMask.init();
        for (String name : new String[] {"floorSprite", "wallNSprite", "wallWSprite", "wallNWSprite", "wallSESprite"})
            out.println("MASK " + name + " " + ((IsoSprite) NewWorldStateProbe.get(WeatherFxMask.class, name)).getName());
        for (Object p : (Object[]) NewWorldStateProbe.get(WeatherFxMask.class, "playerMasks"))
            out.println("PLAYER " + NewWorldStateProbe.get(p, "maskEnabled") + " " + NewWorldStateProbe.get(p, "hasMaskToDraw") + " "
                + NewWorldStateProbe.get(p, "isFirstSquare"));
    }

    static void run(String[] args) throws Exception {
        PrintStream out = System.out;
        System.setOut(System.err);
        ForageInitProbe.setup(args);
        ForageInitProbe.seed(RandStandard.INSTANCE, 3);
        ClimateManager cm = new ClimateManager();
        ClimateManager.setInstance(cm);
        GameTime.getInstance().load();
        cm.init(IsoWorld.instance.getMetaGrid());
        out.println("== state");
        windows(out, "GLASS", CellLoader.glassRemovedWindowSpriteMap);
        windows(out, "OPEN", CellLoader.openWindowSpriteMap);
        windows(out, "SMASHED", CellLoader.smashedWindowSpriteMap);
        out.println("OFFSETS " + cm.getSimplexOffsetA() + " " + cm.getSimplexOffsetB() + " " + cm.getSimplexOffsetC() + " " + cm.getSimplexOffsetD());
        ClimateProbe.colours(out, cm);
        ClimateProbe.forecasts(out, cm);
        for (int i = 0; i < cm.getFloatMax(); i++)
            out.println("FLOAT " + i + " " + cm.getClimateFloat(i).getFinalValue() + " " + cm.getClimateFloat(i).getInternalValue());
        out.println("STATE " + cm.getSnowFracNow() + " " + cm.getSnowStrength() + " " + NewWorldStateProbe.get(cm, "canDoWinterSprites") + " "
            + cm.getWindPower() + " " + cm.getAirMass() + " " + NewWorldStateProbe.get(cm, "winterIsComing"));
        snow(out, cm);
        for (float f : new float[] {cm.getFogIntensity(), 0.35F, 1.5F, -0.25F}) fog(out, cm, f);
        masks(out);
        effects(out, cm);
        out.flush();
        Runtime.getRuntime().halt(0);
    }

    public static void main(String[] args) {
        try {
            run(args);
        } catch (Throwable failure) {
            failure.printStackTrace(System.err);
            Runtime.getRuntime().halt(1);
        }
    }
}
