use crate::java;
use crate::zombie::util::string_utils;

/// zombie.core.math.PZMath.clamp (int).
pub fn clamp_i32(val: i32, min: i32, max: i32) -> i32 {
    if val < min {
        min
    } else if val > max {
        max
    } else {
        val
    }
}

/// zombie.core.math.PZMath.clamp (float). NaN passes through, as in Java.
pub fn clamp(val: f32, min: f32, max: f32) -> f32 {
    if val < min {
        min
    } else if val > max {
        max
    } else {
        val
    }
}

/// zombie.core.math.PZMath.clamp_01.
pub fn clamp_01(val: f32) -> f32 {
    clamp(val, 0.0, 1.0)
}

/// zombie.core.math.PZMath.tryParseInt.
pub fn try_parse_int(var_str: Option<&str>, default_val: i32) -> i32 {
    if string_utils::is_null_or_whitespace(var_str) {
        return default_val;
    }
    java::parse_int(java::trim(var_str.unwrap_or(""))).unwrap_or(default_val)
}

/// zombie.core.math.PZMath.tryParseFloat: `default_val` for a null or blank string and for a NumberFormatException of
/// `Float.parseFloat(varStr.trim())` (hexadecimal floating-point text is not ported: see `java::parse_float`).
pub fn try_parse_float(var_str: Option<&str>, default_val: f32) -> f32 {
    if string_utils::is_null_or_whitespace(var_str) {
        return default_val;
    }
    java::parse_float(java::trim(var_str.unwrap_or(""))).unwrap_or(default_val)
}

/// zombie.core.math.PZMath.fastfloor (float).
pub fn fastfloor(val: f32) -> i32 {
    let xi = val as i32;
    if val < xi as f32 {
        xi - 1
    } else {
        xi
    }
}

/// zombie.core.math.PZMath.fastfloor (double).
pub fn fastfloor_f64(val: f64) -> i32 {
    let xi = val as i32;
    if val < xi as f64 {
        xi - 1
    } else {
        xi
    }
}

/// zombie.core.math.PZMath.coorddivision.
pub fn coorddivision(value: i32, divisor: i32) -> i32 {
    fastfloor(value as f32 / divisor as f32)
}

/// zombie.core.math.PZMath.coordmodulo.
pub fn coordmodulo(value: i32, divisor: i32) -> i32 {
    value - fastfloor(value as f32 / divisor as f32) * divisor
}

/// zombie.core.math.PZMath.equal (float, float, float).
pub fn equal(a: f32, b: f32, delta: f32) -> bool {
    (b - a).abs() < delta
}

/// zombie.core.math.PZMath.equal (float, float): the default delta 1.0E-7F.
pub fn equal_default(a: f32, b: f32) -> bool {
    equal(a, b, 1.0E-7)
}

/// zombie.core.math.PZMath.abs (float): `val * sign(val)`.
pub fn abs(val: f32) -> f32 {
    val * sign(val) as f32
}

/// zombie.core.math.PZMath.lerp (float, float, float).
pub fn lerp(src: f32, dest: f32, alpha: f32) -> f32 {
    src + (dest - src) * alpha
}

/// zombie.core.math.PZMath.c_lerp: cosine interpolation, `Math.cos` as StrictMath's fdlibm.
pub fn c_lerp(src: f32, dest: f32, alpha: f32) -> f32 {
    let t2 = (1.0 - crate::java_fdlibm::cos(f64::from(alpha * std::f32::consts::PI))) as f32 / 2.0;
    src * (1.0 - t2) + dest * t2
}

/// zombie.core.math.PZMath.max (float).
pub fn max(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}

/// zombie.core.math.PZMath.min (float).
pub fn min(a: f32, b: f32) -> f32 {
    if a > b {
        b
    } else {
        a
    }
}

/// zombie.core.math.PZMath.roundFloat.
pub fn round_float(value: f32, scale: i32) -> f32 {
    let mut pow = 10i32;
    for _ in 1..scale {
        pow = pow.wrapping_mul(10);
    }
    let tmp = value * pow as f32;
    let tmp_sub = tmp - tmp as i32 as f32;
    let rounded = if value >= 0.0 {
        if tmp_sub >= 0.5 {
            tmp + 1.0
        } else {
            tmp
        }
    } else if tmp_sub >= -0.5 {
        tmp
    } else {
        tmp - 1.0
    };
    rounded as i32 as f32 / pow as f32
}

/// zombie.core.math.PZMath.sign (float).
pub fn sign(val: f32) -> i32 {
    if val > 0.0 {
        1
    } else if val < 0.0 {
        -1
    } else {
        0
    }
}

/// zombie.core.math.PZMath.roundToNearest
pub fn round_to_nearest(val: f32) -> f32 {
    floor(val + 0.5 * sign(val) as f32)
}

/// zombie.core.math.PZMath.roundToInt
pub fn round_to_int(val: f32) -> i32 {
    (round_to_nearest(val) + 1.0E-4) as i32
}

/// zombie.core.math.PZMath.floor (float).
pub fn floor(val: f32) -> f32 {
    fastfloor(val) as f32
}

/// zombie.core.math.PZMath.ceil (float): `(int)(val + 0.9999999F)` for val >= 0, else `(int)(val - 1.0E-7F)`.
pub fn ceil(val: f32) -> f32 {
    if val >= 0.0 {
        (val + 0.999_999_9_f32) as i32 as f32
    } else {
        (val - 1.0E-7_f32) as i32 as f32
    }
}

/// zombie.core.math.PZMath.frac.
pub fn frac(val: f32) -> f32 {
    val - floor(val)
}

/// zombie.core.math.PZMath.wrap (float val, float range).
pub fn wrap_range(val: f32, range: f32) -> f32 {
    if range <= 0.0 {
        0.0
    } else if val < 0.0 {
        let multiple_negative = -val / range;
        let frac_up = 1.0 - frac(multiple_negative);
        frac_up * range
    } else {
        frac(val / range) * range
    }
}

/// zombie.core.math.PZMath.wrap (float val, float min, float max).
pub fn wrap(val: f32, min_v: f32, max_v: f32) -> f32 {
    let real_max = max(max_v, min_v);
    let real_min = min(max_v, min_v);
    let range = real_max - real_min;
    let rel_val = val - real_min;
    real_min + wrap_range(rel_val, range)
}

/// zombie.core.math.PZMath.degToRad: `(float) (Math.PI / 180.0) * degrees`.
pub fn deg_to_rad(degrees: f32) -> f32 {
    (std::f64::consts::PI / 180.0) as f32 * degrees
}

/// zombie.core.math.PZMath.radToDeg
pub fn rad_to_deg(radians: f32) -> f32 {
    (180.0f32 / std::f64::consts::PI as f32) * radians
}

/// zombie.core.math.PZMath.getClosestAngle: both angles wrapped to one turn, their difference wrapped to (-PI, PI).
pub fn get_closest_angle(rads_a: f32, rads_b: f32) -> f32 {
    let angle_a = wrap_range(rads_a, (std::f64::consts::PI * 2.0) as f32);
    let angle_b = wrap_range(rads_b, (std::f64::consts::PI * 2.0) as f32);
    let diff = angle_b - angle_a;
    wrap(
        diff,
        -(std::f64::consts::PI as f32),
        std::f64::consts::PI as f32,
    )
}

/// zombie.core.math.PZMath.lerpAngle
pub fn lerp_angle(src: f32, dest: f32, alpha: f32) -> f32 {
    let diff = get_closest_angle(src, dest);
    let lerped = src + alpha * diff;
    wrap(
        lerped,
        -(std::f64::consts::PI as f32),
        std::f64::consts::PI as f32,
    )
}

/// zombie.core.math.PZMath.lerpFunc_EaseOutQuad
pub fn lerp_func_ease_out_quad(x: f32) -> f32 {
    x * x
}

/// zombie.core.math.PZMath.lerpFunc_EaseInQuad
pub fn lerp_func_ease_in_quad(x: f32) -> f32 {
    let rev_x = 1.0 - x;
    1.0 - rev_x * rev_x
}

/// zombie.core.math.PZMath.lerpFunc_EaseOutInQuad
pub fn lerp_func_ease_out_in_quad(x: f32) -> f32 {
    if x < 0.5 {
        lerp_func_ease_out_quad(x) * 2.0
    } else {
        0.5 + lerp_func_ease_in_quad(2.0 * x - 1.0) / 2.0
    }
}
