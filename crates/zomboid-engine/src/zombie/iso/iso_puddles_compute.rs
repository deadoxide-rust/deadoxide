//! zombie.iso.IsoPuddlesCompute: how deep the puddle of a square is, computed on the CPU as the puddle shader does.
//!
//! NOT PORTED: the callers (`IsoGridSquare.getPuddlesInGround` and its cache, the footsteps, the drawing). The inputs
//! the original reads from Core, IsoCamera, IsoPuddles and the square's IsoPuddlesGeometry are `Puddle`'s fields.
use crate::java_fdlibm;

/// What computePuddle reads.
#[derive(Clone, Copy, Debug)]
pub struct Puddle {
    /// The square.
    pub at: (i32, i32, i32),
    /// Core.getUseShaders.
    pub use_shaders: bool,
    /// Core.getPerfPuddles / getPerfPuddlesOnLoad.
    pub perf_puddles: i32,
    pub perf_puddles_on_load: i32,
    /// IsoPuddles.getPuddlesSize.
    pub puddles_size: f32,
    /// IsoPuddles.getShaderOffsetMain: the camera's offset (with the jiggle) and the offscreen size.
    pub shader_offset: [f32; 4],
    /// IsoCamera.frameState offX, offY, offscreenWidth, offscreenHeight.
    pub camera: (f32, f32, i32, i32),
    /// The square's IsoPuddlesGeometry: ([0] + [2]) * 0.5 of pdne, pdnw, pda.
    pub dirs: (f32, f32, f32),
}

fn fract(a: f32) -> f32 {
    a - a.floor()
}

fn mix(x: f32, y: f32, a: f32) -> f32 {
    x * (1.0 - a) + y * a
}

/// org.joml.Vector3f.dot without fused multiply-add.
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + (a[1] * b[1] + a[2] * b[2])
}

fn add(a: [f32; 3], x: f32, y: f32, z: f32) -> [f32; 3] {
    [a[0] + x, a[1] + y, a[2] + z]
}

/// zombie.iso.IsoPuddlesCompute.FuncHash
fn func_hash(p: [f32; 3]) -> f32 {
    let x = dot(p, [17.1, 31.7, 32.6]);
    let y = dot(p, [29.5, 13.3, 42.6]);
    fract(
        (java_fdlibm::sin(f64::from(x) * 2.1 + 1.1) + java_fdlibm::sin(f64::from(y) * 2.5 + 1.5))
            as f32,
    )
}

/// zombie.iso.IsoPuddlesCompute.FuncNoise
fn func_noise(p: [f32; 3]) -> f32 {
    let j = [p[0].floor(), p[1].floor(), p[2].floor()];
    let f = [fract(p[0]), fract(p[1]), fract(p[2])].map(|v| v * v * (4.5 - 3.5 * v));
    let corner = |x, y, z| func_hash(add(j, x, y, z));
    let r1 = mix(func_hash(j), corner(1.0, 0.0, 0.0), f[0]);
    let r2 = mix(corner(0.0, 1.0, 0.0), corner(1.0, 1.0, 0.0), f[0]);
    let r3 = mix(corner(0.0, 0.0, 1.0), corner(1.0, 0.0, 1.0), f[0]);
    let r4 = mix(corner(0.0, 1.0, 1.0), corner(1.0, 1.0, 1.0), f[0]);
    mix(mix(r1, r2, f[1]), mix(r3, r4, f[1]), f[2])
}

/// zombie.iso.IsoPuddlesCompute.PerlinNoise with `hdQuality` false, which computePuddle always leaves it.
fn perlin_noise(p: [f32; 3]) -> f32 {
    func_noise(p) * 0.4
}

/// zombie.iso.IsoPuddlesCompute.getPuddles
#[allow(clippy::approx_constant)] // the original's Pi is 3.1415F
fn get_puddles(uv: (f32, f32), (ne, nw, all): (f32, f32, f32), size: f32) -> f32 {
    let (u, v) = (uv.0 * 10.0, uv.1 * 10.0);
    let mut s = 1.02 * size;
    for (dir, t) in [
        (ne, f64::from(u) * 1.0 + f64::from(v) * 2.0),
        (nw, f64::from(u) * 1.0 - f64::from(v) * 2.0),
    ] {
        // the original writes 3.1415F
        let t = t * f64::from(3.1415f32) * 1.0;
        s = (f64::from(s) + f64::from(dir) * java_fdlibm::sin(t) * java_fdlibm::cos(t) * 2.0)
            as f32;
    }
    s = (f64::from(s) + f64::from(all) * 0.3) as f32;
    let b = perlin_noise([u * 1.0, 0.0, v * 2.0]);
    let a = (s * b).min(0.7);
    let b = perlin_noise([u * 0.7, 1.0, v * 0.7]).min(0.7);
    a + b
}

/// zombie.iso.IsoPuddlesCompute.computePuddle for the client. `low_quality` is PerformanceSettings.puddlesQuality 2:
/// the level comes from the height map texture, `pixel(u, v)` of it in 0..1 (`None` before it is loaded).
pub fn compute_puddle(
    q: &Puddle,
    low_quality: bool,
    pixel: &dyn Fn(f32, f32) -> Option<[u8; 3]>,
) -> f32 {
    let (sx, sy, sz) = q.at;
    if !q.use_shaders
        || q.perf_puddles_on_load == 3
        || q.perf_puddles == 3
        || (q.perf_puddles > 0 && sz > 0)
        || q.puddles_size <= 0.0
    {
        return -0.1;
    }
    let dirs = if q.perf_puddles <= 1 {
        q.dirs
    } else {
        (0.0, 0.0, 1.0)
    };
    let [mut ox, mut oy, ow, oh] = q.shader_offset;
    if low_quality {
        oy *= -1.0;
    }
    ox -= 90000.0;
    oy -= 640000.0;
    if low_quality {
        ox += 512.0;
        oy += 512.0;
    }
    let (off_x, off_y, width, height) = q.camera;
    let (tx, ty) = (
        sx as f32 + 0.5 - sz as f32 * 3.0,
        sy as f32 + 0.5 - sz as f32 * 3.0,
    );
    // IsoUtils.XToScreen / YToScreen at z 0 of screen level 0
    let x = (tx * 64.0 - ty * 64.0 - off_x as i32 as f32) / width as f32;
    let mut y = (ty * 32.0 + tx * 32.0 - off_y as i32 as f32) / height as f32;
    if low_quality {
        y = -y;
    }
    let level_z = sz as f32 * 7.0;
    let uv = (
        (x * ow + ox) * 8.0e-4 + level_z,
        (y * oh + oy) * 8.0e-4 + level_z,
    );
    if low_quality {
        let wrap = |v: f32| {
            let v = v * 0.5 % 1.0;
            if v < 0.0 {
                v + 1.0
            } else {
                v
            }
        };
        let Some([r, g, b]) = pixel(wrap(uv.0), wrap(uv.1)) else {
            return -1.0;
        };
        let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
        let level = mix(mix(b, r, dirs.0), g, dirs.1);
        let levelf = f64::from(level).powf(f64::from(0.3f32)).min(1.0) as f32 + level;
        levelf * q.puddles_size - 0.24
    } else {
        let level = f64::from(get_puddles(uv, dirs, q.puddles_size)).powf(2.0) as f32;
        let levelf = f64::from(level).powf(0.3).min(1.0) as f32 + level;
        levelf * q.puddles_size - 0.24
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gates_and_range() {
        let q = Puddle {
            at: (10, 20, 0),
            use_shaders: true,
            perf_puddles: 0,
            perf_puddles_on_load: 0,
            puddles_size: 1.0,
            shader_offset: [0.0, 0.0, 1920.0, 1080.0],
            camera: (0.0, 0.0, 1920, 1080),
            dirs: (0.0, 0.0, 1.0),
        };
        let none = |_, _| None;
        for off in [
            Puddle {
                use_shaders: false,
                ..q
            },
            Puddle {
                perf_puddles: 3,
                ..q
            },
            Puddle {
                puddles_size: 0.0,
                ..q
            },
            Puddle {
                at: (10, 20, 1),
                perf_puddles: 1,
                ..q
            },
        ] {
            assert_eq!(compute_puddle(&off, false, &none), -0.1);
        }
        // the height map not loaded yet
        assert_eq!(compute_puddle(&q, true, &none), -1.0);
        // a white texel: level 1, levelf 2, times the size, less the threshold
        assert_eq!(compute_puddle(&q, true, &|_, _| Some([255; 3])), 2.0 - 0.24);
        // both noises are under 0.4, so the sum squared stays under 0.64
        let v = compute_puddle(&q, false, &none);
        assert!((-0.24..1.6).contains(&v), "{v}");
    }
}
