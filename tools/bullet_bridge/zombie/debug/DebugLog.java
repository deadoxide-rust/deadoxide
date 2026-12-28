package zombie.debug;

/** What the library logs through (our own class, no game code). */
public class DebugLog {
    public static void nativeLog(String type, String severity, String text) {
        if (!"Trace".equalsIgnoreCase(severity) && !"Debug".equalsIgnoreCase(severity) && !"General".equalsIgnoreCase(severity)) {
            System.err.println("PZBullet " + severity + ": " + text);
        }
    }
}
