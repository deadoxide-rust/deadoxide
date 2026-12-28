import java.io.ByteArrayOutputStream;
import java.io.FileDescriptor;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.PrintStream;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.MethodTransform;
import java.lang.classfile.Opcode;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.MethodTypeDesc;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayDeque;
import java.util.HashMap;
import java.util.Map;
import zombie.core.Core;
import zombie.gameStates.GameState;
import zombie.gameStates.GameStateMachine;

/** Oracle probe (tools/oracle.sh gamestates): the ORIGINAL zombie.gameStates.GameStateMachine over scripted GameState
 * subclasses (tests/gamestates_cases.txt), and the ORIGINAL TermsOfServiceState driven by it. TermsOfServiceState runs
 * from its own bytecode, loaded once more in a child class loader with the calls that need Lua or a GL window
 * redirected here (java.lang.classfile): LuaEventManager.triggerEvent (logged; calls fromLua0 as the case's `lua` line
 * says), UIManager.clearArrays/render and Core.StartFrame/EndFrame/StartFrameUI/EndFrameUI (logged). Prints every
 * callback, the machine's own console lines, and after each command the machine's and TOS's fields. */
public class GameStatesProbe {
    static final String TOS = "zombie.gameStates.TermsOfServiceState";
    static GameStateMachine machine;
    static Map<String, GameState> states;
    static Class<?> tosClass;
    static GameState tos;
    static String[] lua = {};
    static boolean startUi = true;

    static String id(GameState s) {
        if (s == null) return "-";
        return s instanceof Scripted x ? x.id : "TOS";
    }

    static final class Scripted extends GameState {
        final String id;
        final ArrayDeque<GameStateMachine.StateAction> actions = new ArrayDeque<>();
        String redirect = "-";
        final Map<String, String> on = new HashMap<>();

        Scripted(String id) { this.id = id; }

        private void called(String what) {
            System.out.println(id + "." + what);
            String f = on.get(what);
            if (f != null) machine.forceNextState(states.get(f));
        }

        @Override public void enter() { called("enter"); }
        @Override public void exit() { called("exit"); }
        @Override public void render() { called("render"); }
        @Override public void yield() { called("yield"); }
        @Override public void reenter() { called("reenter"); }
        @Override public GameState redirectState() { called("redirect"); return states.get(redirect); }
        @Override public GameStateMachine.StateAction update() {
            called("update");
            GameStateMachine.StateAction a = actions.poll();
            return a == null ? GameStateMachine.StateAction.Continue : a;
        }
    }

    public static void trigger(String event, Object o) throws Throwable {
        System.out.println("triggerEvent " + event + " " + (o == tos ? "TOS" : "?"));
        for (String f : lua) fromLua(f);
    }
    public static void clearArrays() { System.out.println("UIManager.clearArrays"); }
    public static void uiRender() { System.out.println("UIManager.render"); }
    public static void startFrame(Core c) { System.out.println("Core.StartFrame"); }
    public static void endFrame(Core c) { System.out.println("Core.EndFrame"); }
    public static boolean startFrameUI(Core c) { System.out.println("Core.StartFrameUI " + startUi); return startUi; }
    public static void endFrameUI(Core c) { System.out.println("Core.EndFrameUI"); }

    static final Map<String, String> REDIRECT = Map.of(
        "zombie/Lua/LuaEventManager.triggerEvent", "trigger",
        "zombie/ui/UIManager.clearArrays", "clearArrays",
        "zombie/ui/UIManager.render", "uiRender",
        "zombie/core/Core.StartFrame", "startFrame",
        "zombie/core/Core.EndFrame", "endFrame",
        "zombie/core/Core.StartFrameUI", "startFrameUI",
        "zombie/core/Core.EndFrameUI", "endFrameUI");

    static Class<?> load() throws Exception {
        byte[] bytes;
        try (InputStream in = GameStatesProbe.class.getClassLoader().getResourceAsStream(TOS.replace('.', '/') + ".class")) {
            bytes = in.readAllBytes();
        }
        ClassFile cf = ClassFile.of();
        ClassDesc probe = ClassDesc.of("GameStatesProbe");
        byte[] code = cf.transformClass(cf.parse(bytes), ClassTransform.transformingMethods(
            MethodTransform.transformingCode((cb, ce) -> {
                if (ce instanceof InvokeInstruction ii) {
                    String to = REDIRECT.get(ii.owner().asInternalName() + "." + ii.name().stringValue());
                    if (to != null) {
                        MethodTypeDesc t = ii.typeSymbol();
                        if (ii.opcode() != Opcode.INVOKESTATIC) t = t.insertParameterTypes(0, ii.owner().asSymbol());
                        cb.invokestatic(probe, to, t);
                        return;
                    }
                }
                cb.with(ce);
            })));
        return new ClassLoader(GameStatesProbe.class.getClassLoader()) {
            Class<?> define() { return defineClass(TOS, code, 0, code.length); }
        }.define();
    }

    static boolean tosField(String name) throws Exception {
        Field f = tosClass.getDeclaredField(name);
        f.setAccessible(true);
        return f.getBoolean(tos);
    }

    static void fromLua(String func) throws Throwable {
        String arg = func.equals("<null>") ? null : func.equals("<empty>") ? "" : func;
        try {
            Object r = tosClass.getMethod("fromLua0", String.class).invoke(tos, arg);
            System.out.println("fromLua0 " + func + " " + r);
        } catch (java.lang.reflect.InvocationTargetException e) {
            Throwable c = e.getCause();
            // the NullPointerException's helpful message names Vineflower-less locals: the class is the behaviour
            System.out.println("fromLua0 " + func + " " + c.getClass().getName()
                + (c instanceof NullPointerException ? "" : ": " + c.getMessage()));
        }
    }

    static void reset() throws Exception {
        machine = new GameStateMachine();
        states = new HashMap<>();
        for (String s : new String[]{"A", "B", "C", "D", "E", "F"}) states.put(s, new Scripted(s));
        tos = (GameState) tosClass.getConstructor().newInstance();
        states.put("TOS", tos);
        lua = new String[0];
        startUi = true;
    }

    static void fields() throws Exception {
        System.out.println("= " + machine.firstrun + " " + machine.loop + " " + machine.stateIndex + " " + machine.loopToState
            + " " + id(machine.current) + " " + id(machine.forceNext) + " " + machine.states.stream().map(GameStatesProbe::id).toList()
            + " tos " + tosField("created") + " " + tosField("exit"));
    }

    public static void main(String[] a) throws Throwable {
        PrintStream stdout = new PrintStream(new FileOutputStream(FileDescriptor.out), false, "UTF-8");
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        System.setOut(new PrintStream(out, true, "UTF-8"));
        tosClass = load();
        for (String line : Files.readAllLines(Path.of(a[0]), StandardCharsets.UTF_8)) {
            if (line.isEmpty() || line.startsWith("#")) continue;
            String[] f = line.split(" ");
            System.out.println("> " + line);
            try {
                switch (f[0]) {
                    case "reset" -> reset();
                    case "add" -> { for (int i = 1; i < f.length; i++) machine.states.add(states.get(f[i])); }
                    case "loop" -> machine.loop = Boolean.parseBoolean(f[1]);
                    case "loopto" -> machine.loopToState = Integer.parseInt(f[1]);
                    case "index" -> machine.stateIndex = Integer.parseInt(f[1]);
                    case "act" -> {
                        for (int i = 2; i < f.length; i++)
                            ((Scripted) states.get(f[1])).actions.add(GameStateMachine.StateAction.valueOf(f[i]));
                    }
                    case "redirect" -> ((Scripted) states.get(f[1])).redirect = f[2];
                    case "on" -> ((Scripted) states.get(f[1])).on.put(f[2], f[3]);
                    case "force" -> machine.forceNextState(states.get(f[1]));
                    case "update" -> {
                        for (int i = 0, n = f.length > 1 ? Integer.parseInt(f[1]) : 1; i < n; i++) {
                            machine.update();
                            fields();
                        }
                    }
                    case "render" -> machine.render();
                    case "lua" -> lua = java.util.Arrays.copyOfRange(f, 1, f.length);
                    case "fromlua" -> fromLua(f[1]);
                    case "ui" -> startUi = Boolean.parseBoolean(f[1]);
                    default -> throw new AssertionError(line);
                }
            } catch (IndexOutOfBoundsException e) {
                System.out.println(e.getClass().getName() + ": " + e.getMessage());
            }
            fields();
        }
        stdout.print(out.toString("UTF-8"));
        stdout.flush();
        System.exit(0);
    }
}
