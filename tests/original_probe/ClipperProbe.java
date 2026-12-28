import java.nio.ByteBuffer;
import java.util.Random;
import zombie.vehicles.Clipper;

/**
 * The native PZClipper: fixed and seeded random polygons through generatePolygons (every clip and join type, offset
 * deltas), getPolygon, triangulate and triangulate2; every float as raw bits.
 */
public class ClipperProbe {
    static final ByteBuffer BB = ByteBuffer.allocateDirect(1 << 20);
    static final StringBuilder OUT = new StringBuilder();
    static Clipper clipper;

    static void add(boolean clip, boolean closed, float... p) {
        BB.clear();
        for (float v : p) BB.putFloat(v);
        clipper.addPath(p.length / 2, BB, clip, closed);
    }

    static void floats(int n) {
        for (int i = 0; i < n; i++) OUT.append(' ').append(Integer.toHexString(Float.floatToRawIntBits(BB.getFloat())));
    }

    static void dump(int ct, double delta, int jt) {
        int n = clipper.generatePolygons(ct, delta, jt);
        OUT.append("gen ").append(ct).append(' ').append(Long.toHexString(Double.doubleToLongBits(delta))).append(' ').append(jt).append(" = ").append(n).append('\n');
        for (int i = 0; i < n; i++) {
            BB.clear();
            clipper.getPolygon(i, BB);
            int count = BB.getShort();
            OUT.append(" p ").append(count);
            floats(count * 2);
            BB.clear();
            int corners = clipper.triangulate(i, BB);
            OUT.append("\n t ").append(corners);
            floats(corners * 2);
            BB.clear();
            int indices = clipper.triangulate2(i, BB);
            OUT.append("\n t2 ").append(indices);
            if (indices >= 3) {
                int np = BB.getShort();
                OUT.append(' ').append(np);
                floats(np * 2);
                for (int k = 0; k < indices; k++) OUT.append(' ').append(BB.getShort());
            }
            OUT.append('\n');
        }
    }

    static final float[][][] SHAPES = {
        // each shape: paths; the first float of a path is its kind (0 subject, 1 clip, 2 open subject)
        {{0, 0, 0, 10, 0, 10, 10, 0, 10}},
        {{0, 0, 0, 0, 10, 10, 10, 10, 0}},
        {{0, 0, 0, 10, 0, 10, 10, 8, 10, 8, 2, 2, 2, 2, 10, 0, 10}},
        {{0, 0, 0, 10, 0, 10, 10, 0, 10}, {1, 3, 3, 7, 3, 7, 7, 3, 7}},
        {{0, 0, 0, 20, 0, 20, 20, 0, 20}, {1, 2, 2, 18, 2, 18, 18, 2, 18}, {0, 5, 5, 15, 5, 15, 15, 5, 15}},
        {{0, 0, 0, 10, 10, 10, 0, 0, 10}},
        {{0, 0, 0, 10, 0, 10, 10, 0, 10}, {0, 10.001f, 0, 20, 0, 20, 10, 10.001f, 10}},
        {{0, 0, 0, 10, 0, 10, 10, 0, 10}, {0, 10, 10, 20, 10, 20, 20, 10, 20}},
        {{0, 0, 0, 10, 0, 10, 10, 0, 10}, {0, 5, 5, 15, 5, 15, 15, 5, 15}, {1, 8, -2, 12, -2, 12, 12, 8, 12}},
        {{0, 1.5f, 2.25f, 200.125f, 3.5f, 201, 6.75f, 90, 5.5f, 40.3f, 80.7f, 36.1f, 81.2f, 86, 4.2f, 2, 5}},
        {{0, 0, 0, 100, 1, 0, 2}},
        {{0, 0, 0, 100, 20, 0, 40}},
        {{0, 0, 0, 5, 0, 10, 0, 10, 10, 5, 10, 0, 10, 0, 5}},
        {{0, 0, 0, 0.004f, 0, 0.004f, 0.004f, 0, 0.004f}},
        {{0, 0, 0, 256, 0, 256, 256, 0, 256}, {1, -768, -768, 1024, -768, 1024, 1024, -768, 1024, -768, 0, 0, 0, 0, 256, 256, 256, 256, 0, -768, 0}},
        {{2, -5, 5, 15, 5, 15, 20}, {1, 0, 0, 10, 0, 10, 10, 0, 10}},
        {{2, 0, 0, 30, 0}, {0, 40, 0, 50, 0, 50, 10}},
    };

    static final double[] DELTAS = {0.0, 1.0, 1.0, 2.0, 4.0, 4.0, 6.0, -0.5, -4.0, 0.0004, 0.0005, 0.0025, 0.0035, -0.0025, 0.0125, 100.0, -100.0};

    static float coord(Random r, int mode) {
        if (mode == 0) return r.nextInt(12);
        if (mode == 1) return r.nextInt(2048) / 8.0F;
        return r.nextFloat() * 300.0F - 20.0F;
    }

    public static void main(String[] args) {
        Clipper.init();
        clipper = new Clipper();
        for (int s = 0; s < SHAPES.length; s++) {
            clipper.clear();
            OUT.append("shape ").append(s).append('\n');
            for (float[] path : SHAPES[s]) {
                float[] p = new float[path.length - 1];
                System.arraycopy(path, 1, p, 0, p.length);
                add(path[0] == 1, path[0] != 2, p);
            }
            for (int ct = 0; ct <= 4; ct++) dump(ct, 0.0, 0);
            for (int jt = 0; jt <= 3; jt++) {
                for (double delta : DELTAS) dump(3, delta, jt);
            }
        }
        double[] deltas = {0.0, 0.0, 0.0025, 0.7, 1.0, 2.0, 4.0, 6.0, -0.3, -1.0, -3.0, 25.0};
        Random r = new Random(12345L);
        for (int c = 0; c < 1500; c++) {
            clipper.clear();
            OUT.append("random ").append(c).append('\n');
            int mode = r.nextInt(3);
            int paths = 1 + r.nextInt(4);
            for (int i = 0; i < paths; i++) {
                int kind = i == 0 ? 0 : r.nextInt(8);
                float[] p = new float[2 * (3 + r.nextInt(7))];
                if (r.nextInt(3) == 0) {
                    float x = coord(r, mode), y = coord(r, mode), w = 1 + coord(r, mode) / 2, h = 1 + coord(r, mode) / 2;
                    p = new float[] {x, y, x + w, y, x + w, y + h, x, y + h};
                } else {
                    for (int k = 0; k < p.length; k++) p[k] = coord(r, mode);
                }
                add(kind >= 1 && kind <= 4, kind != 7, p);
            }
            int ct = r.nextInt(4) == 0 ? 1 + r.nextInt(4) : 3;
            double delta = deltas[r.nextInt(deltas.length)];
            dump(ct, delta, r.nextInt(4));
        }
        System.out.print(OUT);
    }
}
