// zombie.vispoly.VisibilityPolygon2.Drawer.renderPolygons / renderToScreen.
// Pass A (visPolygon.vert/.frag): the shadow triangles write only their depth (`vDepth`, GL_LEQUAL, depth writes on), so
// overlapping triangles keep the nearest one. Pass B (visibilityBlur.frag): one full-screen quad takes that depth
// (`gl_FragDepth = texture2D(depth, screenUV).r`) and blends black with alpha `BASE_OPACITY * viewConeOpacity` over the
// scene where the depth test against the world's depth passes: the shadow darkens the surfaces behind its polygons.
struct U {
    center: vec2<f32>,
    scale: vec2<f32>,
    colour: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var shadow_depth: texture_depth_2d;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) depth: f32,
};
@vertex
fn vs_poly(@location(0) p: vec3<f32>) -> VOut {
    let ndc = (p.xy - u.center) * u.scale * vec2<f32>(1.0, -1.0);
    var o: VOut;
    o.pos = vec4<f32>(ndc, 0.5, 1.0);
    o.depth = p.z;
    return o;
}
struct DepthOut {
    @builtin(frag_depth) depth: f32,
};
@fragment
fn fs_poly(i: VOut) -> DepthOut {
    var o: DepthOut;
    o.depth = clamp(i.depth, 0.0, 1.0);
    return o;
}

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(p * 2.0 - vec2<f32>(1.0), 0.5, 1.0);
}
struct BlitOut {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};
@fragment
fn fs_blit(@builtin(position) frag: vec4<f32>) -> BlitOut {
    let d = textureLoad(shadow_depth, vec2<i32>(frag.xy), 0);
    // nothing drawn here: the original's quad would pass only over the cleared background
    if d >= 1.0 {
        discard;
    }
    var o: BlitOut;
    o.colour = u.colour;
    o.depth = d;
    return o;
}
