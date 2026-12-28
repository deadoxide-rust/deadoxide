// The vehicles' shaders: vehicle_noreflect, vehicle_multiuv_noreflect, vehicle_norandom_multiuv_noreflect and
// vehiclewheel, told apart by `params.x`. NOT PORTED: the reflections of the sky box (option "Perf reflections").
struct Vehicle {
    clip_x: vec4<f32>,
    clip_y: vec4<f32>,
    clip_z: vec4<f32>,
    ambient: vec4<f32>,
    light_dir: array<vec4<f32>, 5>,
    light_col: array<vec4<f32>, 5>,
    // TexturePainColor: hue, saturation, value, alpha
    paint: vec4<f32>,
    // the shader (0 wheel, 1 vehicle, 2 multiuv, 3 norandom_multiuv), TextureRustA
    params: vec4<f32>,
    // of each zone of the mask: uninstall, lights, damage 1, damage 2
    zone_a: array<vec4<f32>, 27>,
    // of each zone: blood 1 (its intensity), blood 2
    zone_b: array<vec4<f32>, 27>,
};
@group(0) @binding(0) var<uniform> u: Vehicle;
@group(1) @binding(0) var filtering: sampler;
@group(1) @binding(1) var t_skin: texture_2d<f32>;
@group(1) @binding(2) var t_rust: texture_2d<f32>;
@group(1) @binding(3) var t_mask: texture_2d<f32>;
@group(1) @binding(4) var t_lights: texture_2d<f32>;
@group(1) @binding(5) var t_damage1_overlay: texture_2d<f32>;
@group(1) @binding(6) var t_damage1_shell: texture_2d<f32>;
@group(1) @binding(7) var t_damage2_overlay: texture_2d<f32>;
@group(1) @binding(8) var t_damage2_shell: texture_2d<f32>;

struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) uv2: vec2<f32>,
    @location(2) normal: vec3<f32>,
};

@vertex
fn vs_main(@location(0) position: vec3<f32>, @location(1) normal: vec3<f32>,
           @location(2) uv: vec2<f32>, @location(3) uv2: vec2<f32>) -> Output {
    let p = vec4<f32>(position, 1.0);
    var o: Output;
    o.position = vec4<f32>(dot(u.clip_x, p), dot(u.clip_y, p), dot(u.clip_z, p), 1.0);
    o.uv = uv;
    o.uv2 = select(uv, uv2, u.params.x >= 2.0);
    o.normal = normal;
    return o;
}

fn unit(v: vec3<f32>) -> vec3<f32> {
    return v * inverseSqrt(max(dot(v, v), 0.000001));
}

fn rgb2hsv(c: vec3<f32>) -> vec3<f32> {
    let k = vec4<f32>(0.0, -1.0 / 3.0, 2.0 / 3.0, -1.0);
    let p = mix(vec4<f32>(c.bg, k.wz), vec4<f32>(c.gb, k.xy), step(c.b, c.g));
    let q = mix(vec4<f32>(p.xyw, c.r), vec4<f32>(c.r, p.yzx), step(p.x, c.r));
    let d = q.x - min(q.w, q.y);
    let e = 1.0e-10;
    return vec3<f32>(abs(q.z + (q.w - q.y) / (6.0 * d + e)), d / (q.x + e), q.x);
}

fn hsv2rgb(c: vec3<f32>) -> vec3<f32> {
    let k = vec4<f32>(1.0, 2.0 / 3.0, 1.0 / 3.0, 3.0);
    let p = abs(fract(c.xxx + k.xyz) * 6.0 - k.www);
    return c.z * mix(k.xxx, clamp(p - k.xxx, vec3<f32>(0.0), vec3<f32>(1.0)), c.y);
}

// A colour in the vehicle's paint: its hue, with the saturation and the value moved by it
fn painted(c: vec3<f32>, paint: vec3<f32>) -> vec3<f32> {
    let sv = clamp(rgb2hsv(c).yz + paint.yz - 0.5, vec2<f32>(0.0), vec2<f32>(0.9999));
    return hsv2rgb(fract(vec3<f32>(paint.x, sv)));
}

// vehicle_common: addBlood
fn add_blood(blood: vec4<f32>, mask_a: f32, intensity: f32, alpha2: f32, under: vec3<f32>) -> vec3<f32> {
    let a = 1.0 - pow(1.0 - blood.a, 3.0);
    let m = 1.0 - pow(1.0 - mask_a, 3.0);
    let intens = clamp(intensity, 0.0, 1.0);
    if (intens < 0.0001) { return under; }
    let fa = clamp((a * m - (1.0 - intens)) / intens, 0.0, 1.0);
    return mix(under, blood.rgb * fa, fa * blood.a * alpha2);
}

fn zone_colour(k: u32) -> vec3<f32> {
    var zones = array<vec3<f32>, 27>(
        vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 1.0, 1.0),
        vec3<f32>(1.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 1.0), vec3<f32>(0.0, 0.0, 1.0),
        vec3<f32>(0.0, 0.5, 0.5), vec3<f32>(0.5, 0.5, 0.0), vec3<f32>(0.5, 0.0, 0.5),
        vec3<f32>(0.0, 0.0, 0.5), vec3<f32>(0.5, 0.0, 0.0), vec3<f32>(0.0, 0.5, 0.0),
        vec3<f32>(0.0, 0.75, 0.75), vec3<f32>(0.75, 0.75, 0.0), vec3<f32>(0.75, 0.0, 0.75),
        vec3<f32>(0.0, 0.0, 0.75), vec3<f32>(0.0, 0.0, 0.0), vec3<f32>(0.25, 0.0, 0.0),
        vec3<f32>(0.75, 0.0, 0.0), vec3<f32>(0.0, 0.75, 0.0), vec3<f32>(0.0, 0.25, 0.0),
        vec3<f32>(0.5, 0.25, 0.0), vec3<f32>(0.5, 0.75, 0.0), vec3<f32>(0.75, 0.75, 0.75),
        vec3<f32>(0.25, 0.25, 0.25), vec3<f32>(1.0, 0.0, 0.5), vec3<f32>(0.0, 1.0, 0.5));
    return zones[k];
}

fn light(normal: vec3<f32>) -> vec3<f32> {
    let n = unit(normal);
    var sum = u.ambient.xyz;
    for (var k = 0u; k < 5u; k += 1u) {
        let d = max(dot(n, unit(u.light_dir[k].xyz)), 0.0);
        // quantise in 3 steps
        sum += u.light_col[k].xyz * (ceil(d * 3.0) / 3.0);
    }
    return clamp(sum, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(i: Output) -> @location(0) vec4<f32> {
    let tex = textureSample(t_skin, filtering, i.uv);
    let mask = textureSample(t_mask, filtering, i.uv).rgb;
    let lamps = textureSample(t_lights, filtering, i.uv);
    let rust = textureSample(t_rust, filtering, i.uv2);
    let overlay1 = textureSample(t_damage1_overlay, filtering, i.uv2);
    let shell1 = textureSample(t_damage1_shell, filtering, i.uv2);
    let overlay2 = textureSample(t_damage2_overlay, filtering, i.uv2);
    let shell2 = textureSample(t_damage2_shell, filtering, i.uv2);
    let lighting = light(i.normal);
    // GL_ALPHA_TEST GL_GREATER 0
    if (u.paint.w <= 0.0) { discard; }
    if (u.params.x < 0.5) {
        return vec4<f32>(tex.rgb * lighting, u.paint.w);
    }
    // the zones' colours are further apart than twice the 0.01 of the original: one at most is found
    var zone = 99u;
    for (var k = 0u; k < 27u; k += 1u) {
        if (length(mask - zone_colour(k)) < 0.01) { zone = k; }
    }
    var a = vec4<f32>(0.0);
    var b = vec4<f32>(0.0);
    if (zone < 27u) {
        a = u.zone_a[zone];
        b = u.zone_b[zone];
    }
    let on = step(vec4<f32>(0.5), a);
    let missing = on.x;
    let lit = on.y;
    let damage1 = on.z;
    let damage2 = on.w;

    var col = tex.rgb;
    var paint = u.paint.xyz;
    if (u.params.x < 2.5) {
        col = mix(col, painted(col, paint), 1.0 - tex.a);
    } else {
        paint = rgb2hsv(tex.rgb);
    }
    if (u.params.x < 1.5) {
        col = mix(col, lamps.rgb, lamps.a * lit);
        col = mix(col, rust.rgb, rust.a * u.params.y);
        col = mix(col, painted(shell1.rgb, paint), shell1.a * damage1);
        col = mix(col, overlay1.rgb, overlay1.a * damage1);
        col = mix(col, painted(shell2.rgb, paint), shell2.a * damage2);
        col = mix(col, overlay2.rgb, overlay2.a * damage2);
        col = mix(col, vec3<f32>(0.2), missing);
        return vec4<f32>(col * lighting, u.paint.w);
    }
    col = mix(col, rust.rgb, rust.a * u.params.y);
    let window = select(0.0, 1.0, zone >= 6u && zone <= 11u);
    let front = zone == 0u || zone == 17u || zone == 18u;
    let tail = zone == 1u || (zone >= 19u && zone <= 22u);
    let no_tint = select(window, 1.0, front || tail);
    let bloody = step(0.5, b.y);
    // blood below the damage on the windows
    col = add_blood(overlay2, overlay1.a, b.x, bloody * window, col);
    col = mix(col, painted(shell1.rgb, paint), shell1.a * 0.75 * damage1 * (1.0 - no_tint));
    col = mix(col, shell1.rgb, shell1.a * damage1 * no_tint);
    col = mix(col, painted(shell2.rgb, paint), shell2.a * 0.75 * damage2 * (1.0 - no_tint));
    col = mix(col, shell2.rgb, shell2.a * damage2 * no_tint);
    // and above it on the body
    col = add_blood(overlay2, overlay1.a, b.x, bloody * (1.0 - window), col);
    col = mix(col, vec3<f32>(0.2), missing);
    col *= lighting;
    // the lamps that shine are not dimmed
    col = mix(col, lamps.rgb, lamps.a * lit);
    return vec4<f32>(col, u.paint.w);
}

// FBORenderShadows: a textured quad on the floor
struct Shadow {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
};

@vertex
fn vs_shadow(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) alpha: f32) -> Shadow {
    var o: Shadow;
    o.position = vec4<f32>(position, 1.0);
    o.uv = uv;
    o.alpha = alpha;
    return o;
}

@fragment
fn fs_shadow(i: Shadow) -> @location(0) vec4<f32> {
    let tex = textureSample(t_skin, filtering, i.uv);
    return vec4<f32>(tex.rgb, tex.a * i.alpha);
}
