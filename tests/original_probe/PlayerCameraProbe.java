import java.io.PrintStream;
import java.lang.reflect.Field;
import zombie.Lua.LuaManager;
import zombie.characters.IsoPlayer;
import zombie.core.Core;
import zombie.input.GameKeyboard;
import zombie.input.Mouse;
import zombie.iso.IsoCamera;
import zombie.iso.PlayerCamera;
import zombie.ui.SpeedControls;

/** zombie.iso.PlayerCamera.update of a player on foot: centring, the pan key, the pan while aiming, the way back. */
public final class PlayerCameraProbe {
    static final int KEY = 30;
    static sun.misc.Unsafe unsafe;

    static String f(float v) { return Integer.toHexString(Float.floatToRawIntBits(v)); }

    static Field field(Class<?> c, String name) throws Exception {
        for (Class<?> k = c; k != null; k = k.getSuperclass()) {
            try {
                Field r = k.getDeclaredField(name);
                r.setAccessible(true);
                return r;
            } catch (NoSuchFieldException e) { }
        }
        throw new NoSuchFieldException(name);
    }

    /** One update exactly `ms` after the last one: again from the same state when the clock moved in between. */
    static void update(PlayerCamera c, int ms) throws Exception {
        String[] names = { "rightClickX", "rightClickY", "rightClickXf", "rightClickYf", "rightClickTargetX", "rightClickTargetY" };
        float[] saved = new float[names.length];
        for (int i = 0; i < names.length; i++) saved[i] = field(PlayerCamera.class, names[i]).getFloat(c);
        Field time = field(PlayerCamera.class, "panTime");
        while (true) {
            for (int i = 0; i < names.length; i++) field(PlayerCamera.class, names[i]).setFloat(c, saved[i]);
            long now = System.currentTimeMillis();
            time.setLong(c, ms < 0 ? -1L : now - ms);
            c.update();
            if (ms < 0 || time.getLong(c) == now) return;
        }
    }

    public static void main(String[] args) throws Exception {
        PrintStream out = System.out;
        System.setOut(System.err);
        Field u = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        u.setAccessible(true);
        unsafe = (sun.misc.Unsafe) u.get(null);
        IsoPlayer p = (IsoPlayer) unsafe.allocateInstance(IsoPlayer.class);
        field(IsoPlayer.class, "health").setFloat(p, 1.0F);
        IsoPlayer.players[0] = p;
        IsoCamera.setCameraCharacter(p);
        SpeedControls speed = (SpeedControls) unsafe.allocateInstance(SpeedControls.class);
        field(SpeedControls.class, "currentSpeed").setInt(speed, 1);
        SpeedControls.instance = speed;
        Core.getInstance().addKeyBinding("PanCamera", KEY, 0, false, false, false);
        boolean[] down = new boolean[256];
        field(GameKeyboard.class, "down").set(null, down);
        field(GameKeyboard.class, "lastDown").set(null, new boolean[256]);
        int[][] screens = { { 1920, 1050 }, { 1366, 768 }, { 800, 1201 } };
        float[] zooms = { 1.0F, 0.25F, 1.1F, 2.5F };
        int[][] mice = { { 960, 525 }, { 1900, 20 }, { 5, 600 }, { 700, 760 } };
        int[] steps = { 16, 7, 33, 0, 100, 9, 700 };
        for (int[] screen : screens) {
            Core.width = screen[0];
            Core.height = screen[1];
            Core.initialWidth = screen[0];
            Core.initialHeight = screen[1];
            for (float zoom : zooms) {
                Core.getInstance().offscreenBuffer.setZoomAndTargetZoom(0, zoom);
                for (int mode = 0; mode < 3; mode++) {
                    PlayerCamera c = IsoCamera.cameras[0] = new PlayerCamera(0);
                    float x = 8303.53F, y = 11689.21F, z = 0.0F;
                    int n = 0;
                    for (int[] mouse : mice) {
                        field(Mouse.class, "x").setInt(null, mouse[0]);
                        field(Mouse.class, "y").setInt(null, mouse[1]);
                        // the last place: nothing held, the camera comes back
                        boolean held = n < 21;
                        down[KEY] = held && mode == 1;
                        // isAiming(): the throwing animation still runs (the other answers need a whole player)
                        Core.getInstance().setOptionPanCameraWhileAiming(held && mode == 2);
                        field(IsoPlayer.class, "attackAnimThrowTimer").setLong(p, Long.MAX_VALUE);
                        for (int ms : steps) {
                            field(IsoPlayer.class, "x").setFloat(p, x);
                            field(IsoPlayer.class, "y").setFloat(p, y);
                            field(IsoPlayer.class, "z").setFloat(p, z);
                            update(c, n == 0 ? -1 : ms);
                            out.println(screen[0] + " " + f(zoom) + " " + mode + " " + n
                                + " off " + f(c.offX) + " " + f(c.offY) + " " + f(c.getOffX()) + " " + f(c.getOffY())
                                + " pan " + f(c.rightClickX) + " " + f(c.rightClickY)
                                + " iso " + f(LuaManager.GlobalObject.screenToIsoX(0, 333.7F, 90.2F, 1.0F))
                                + " " + f(LuaManager.GlobalObject.screenToIsoY(0, 333.7F, 90.2F, 1.0F))
                                + " screen " + f(LuaManager.GlobalObject.isoToScreenX(0, 8300.25F, 11690.5F, 1.0F))
                                + " " + f(LuaManager.GlobalObject.isoToScreenY(0, 8300.25F, 11690.5F, 1.0F)));
                            x += 0.137F;
                            y -= 0.061F;
                            z += 0.04F;
                            n++;
                        }
                    }
                }
            }
        }
        out.flush();
        System.exit(0);
    }
}
