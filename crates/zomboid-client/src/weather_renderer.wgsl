// The weather in front of the world: the particles of IsoWeatherFX, the splashes of IsoGridSquare.renderRainSplash, the
// mask of WeatherFxMask and the fog of ImprovedFogDrawer (media/shaders/fog.vert, fog.frag; textureInfo.x, a debug
// switch, is left out).
struct U {
    // offscreen width, height, zoom, 1 + DesaturationVal (0: no screen pass)
    screen: vec4<f32>,
    // octaves, alpha, 2, 1 when the particles go through the mask
    texture_info: vec4<f32>,
    world_offset: vec4<f32>,
    scaling: vec4<f32>,
    color: vec4<f32>,
    param: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var mask: texture_2d<f32>;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

// screen.frag `screenWorld`, as in world_fbo_composite.wgsl, for a colour that is not premultiplied
fn screen_pass(c: vec3<f32>) -> vec3<f32> {
    if u.screen.w < 1.0 {
        return c;
    }
    let luma = vec3<f32>(0.2126, 0.7152, 0.0722);
    var d = mix(c, vec3<f32>(dot(luma, c)), u.screen.w - 1.0);
    d = clamp(d, vec3<f32>(0.0), vec3<f32>(1.0));
    let e = mix(d, vec3<f32>(dot(luma, d)), 0.1);
    return clamp(e * 1.2 - vec3<f32>(0.08), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn to_clip(p: vec2<f32>, depth: f32) -> vec4<f32> {
    let n = p / u.screen.xy * 2.0 - vec2<f32>(1.0);
    return vec4<f32>(n.x, -n.y, clamp(depth, 0.0, 1.0), 1.0);
}

struct Quad {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};
@vertex
fn vs_quad(
    @location(0) p: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) depth: f32,
) -> Quad {
    var o: Quad;
    o.pos = to_clip(p, depth);
    o.uv = uv;
    o.color = color;
    return o;
}
@fragment
fn fs_quad(i: Quad) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, i.uv) * i.color;
    let m = textureLoad(mask, vec2<i32>(i.pos.xy), 0).r * u.texture_info.w;
    return vec4<f32>(screen_pass(c.rgb), c.a * (1.0 - m));
}
@fragment
fn fs_splash(i: Quad) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, i.uv) * i.color;
    return vec4<f32>(screen_pass(c.rgb), c.a);
}
@fragment
fn fs_mask(i: Quad) -> @location(0) vec4<f32> {
    return i.color;
}

struct Fog {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) rect: vec4<f32>,
    @location(1) @interpolate(flat) row: vec2<f32>,
};
@vertex
fn vs_fog(
    @builtin(vertex_index) vi: u32,
    @location(0) rect: vec4<f32>,
    // offset, layer alpha, depth at the top, depth at the bottom
    @location(1) info: vec4<f32>,
) -> Fog {
    let corner = vec2<f32>(f32(vi & 1u), f32((vi >> 1u) & 1u));
    var o: Fog;
    o.pos = to_clip(mix(rect.xy, rect.zw, corner), mix(info.z, info.w, corner.y));
    // setRectangleInfo2((int)sx, (int)sy, (int)(ex - sx), (int)(ey - sy))
    o.rect = vec4<f32>(trunc(rect.xy), trunc(rect.zw - rect.xy));
    o.row = info.xy;
    return o;
}

fn fog_noise(fcoord: vec2<f32>) -> f32 {
    let scale = 0.0008;
    let uv = (fcoord * u.screen.xy * scale + u.world_offset.xy * scale) * 0.25;
    var amplitude = 0.5;
    var total = amplitude;
    var value = amplitude * textureSampleLevel(tex, samp, uv + u.scaling.xy * 0.00035, 0.0).r;
    amplitude *= 0.5;
    total += amplitude;
    value += amplitude * textureSampleLevel(tex, samp, uv + u.scaling.xy * 0.00070, 0.0).g;
    amplitude *= 0.5;
    total += amplitude;
    value += amplitude * textureSampleLevel(tex, samp, (uv + u.scaling.xy * 0.00040) * 3.0, 0.0).b;
    return clamp(0.5 + 0.5 * (value / total), 0.0, 1.0);
}

fn alpha_borders(coord: vec2<f32>, fcoord: vec2<f32>, rect: vec4<f32>, offset: f32) -> f32 {
    var scale = 0.00035;
    var uv = fcoord * u.screen.xy * scale + u.world_offset.xy * scale + vec2<f32>(offset);
    var n = textureSampleLevel(tex, samp, uv, 0.0).a;
    let n2 = textureSampleLevel(tex, samp, uv + vec2<f32>(0.5), 0.0).a;
    var at = rect.xy / u.screen.xy;
    let dim = rect.zw / u.screen.xy;
    at.y = 1.0 - at.y;
    let p = vec2<f32>((coord.x - at.x) / dim.x, (at.y - coord.y) / dim.y);
    // top, bottom
    var height = u.param.x - u.param.x * 0.5 * n;
    var alpha = min(p.y / height, 1.0);
    height = u.param.y - u.param.y * 0.5 * n2;
    alpha = min(max((1.0 - p.y) / height, 0.0), alpha);
    // right, left
    let sides = 32.0 * u.texture_info.z / u.screen.x / dim.x;
    alpha = min(max((1.0 - p.x) / sides, 0.0), alpha);
    alpha = min(p.x / sides, alpha);
    scale = 0.00085;
    uv = fcoord * u.screen.xy * scale + u.world_offset.xy * scale + vec2<f32>(offset);
    n = textureSampleLevel(tex, samp, uv, 0.0).a;
    alpha += (1.0 - alpha) * (n * alpha);
    alpha *= alpha;
    return clamp(alpha, 0.0, 1.0);
}

fn alpha_circle(alpha: f32, rad: f32, coord: vec2<f32>, zoom: f32) -> f32 {
    let center = vec2<f32>(
        0.5 - u.world_offset.z / u.screen.x,
        0.5 + u.world_offset.w / u.screen.y,
    );
    let base = smoothstep(0.01, 0.99, distance(coord, center) * rad * zoom);
    return alpha + (1.0 - alpha) * base;
}

@fragment
fn fs_fog(i: Fog) -> @location(0) vec4<f32> {
    let zoom = u.screen.z;
    let height = u.screen.y / zoom;
    // gl_FragCoord: from the bottom
    let frag = vec2<f32>(i.pos.x, height - i.pos.y);
    let coord = frag * zoom / u.screen.xy;
    let around = alpha_circle(u.param.z, u.param.w, coord, zoom);
    let fcoord = vec2<f32>(frag.x / (u.screen.x / zoom), 1.0 - frag.y / height);
    let border = alpha_borders(coord, fcoord, i.rect, i.row.x);
    let n = fog_noise(fcoord);
    var alpha = max(0.0, (n - 0.50) / 0.50);
    alpha = clamp(alpha * u.texture_info.y * around * border * i.row.y, 0.0, 1.0);
    return vec4<f32>(screen_pass(n * u.color.rgb), alpha);
}
