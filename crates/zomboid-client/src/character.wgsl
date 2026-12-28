// Original immutable Human mesh and per-draw bone palette.
struct CharacterView {
    clip_x: vec4<f32>,
    clip_y: vec4<f32>,
    clip_z: vec4<f32>,
    // basicEffect.frag's AmbientColour, its Alpha in w, and Light0..4Direction / Light0..4Colour (xyz; model space)
    ambient: vec4<f32>,
    light_dir: array<vec4<f32>, 5>,
    light_col: array<vec4<f32>, 5>,
    skin_mode: vec4<u32>,
};
@group(0) @binding(0) var<uniform> camera: CharacterView;
@group(0) @binding(1) var skin: texture_2d<f32>;
@group(0) @binding(2) var skin_sampler: sampler;
struct BoneRows {
    x: vec4<f32>,
    y: vec4<f32>,
    z: vec4<f32>,
};
@group(0) @binding(3) var<storage, read> bones: array<BoneRows>;

// HelperFunctions.ApplyBlendBone: explicit row layout, no normal
// renormalization, no translation for skinned normals.
fn linear(m: BoneRows, v: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        m.x.x * v.x + m.x.y * v.y + m.x.z * v.z,
        m.y.x * v.x + m.y.y * v.y + m.y.z * v.z,
        m.z.x * v.x + m.z.y * v.y + m.z.z * v.z);
}

fn translation(m: BoneRows) -> vec3<f32> {
    return vec3<f32>(m.x.w, m.y.w, m.z.w);
}

struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) normal: vec3<f32>,
};

@vertex
fn vs_main(@location(0) position: vec3<f32>, @location(1) normal: vec3<f32>,
           @location(2) uv: vec2<f32>, @location(3) weights: vec4<f32>,
           @location(4) indices: vec4<u32>) -> Output {
    var skinned_position = vec3<f32>(0.0);
    var skinned_normal = vec3<f32>(0.0);
    if (camera.skin_mode.x == 1u) {
        let m = bones[0];
        skinned_position = linear(m, position) + translation(m);
        skinned_normal = linear(m, normal) + translation(m) * 0.0;
    } else {
        // Indices (also those of zero-weight slots) are validated on CPU.
        // Keep four influences in original order and skip nonpositive weights.
        for (var i = 0u; i < 4u; i += 1u) {
            let weight = weights[i];
            if (weight > 0.0) {
                let m = bones[indices[i]];
                skinned_position += (linear(m, position) + translation(m)) * weight;
                skinned_normal += linear(m, normal) * weight;
            }
        }
    }
    let p = vec4<f32>(skinned_position, 1.0);
    var o: Output;
    o.position = vec4<f32>(dot(camera.clip_x, p), dot(camera.clip_y, p), dot(camera.clip_z, p), 1.0);
    o.uv = uv;
    o.normal = skinned_normal;
    return o;
}

@fragment
fn fs_main(i: Output) -> @location(0) vec4<f32> {
    let tex = textureSample(skin, skin_sampler, i.uv);
    // basicEffect.frag: the alpha threshold, five diffuse lights plus the ambient, each channel capped at 1.
    // Not ported: HueChange, TintColour (white here).
    if (tex.a < 0.01) { discard; }
    let n = i.normal * inverseSqrt(max(dot(i.normal, i.normal), 0.000001));
    var lighting = vec3<f32>(0.0);
    for (var k = 0u; k < 5u; k += 1u) {
        let d = camera.light_dir[k].xyz;
        let dotprod = max(dot(n, d * inverseSqrt(max(dot(d, d), 0.000001))), 0.0);
        lighting += camera.light_col[k].xyz * dotprod;
    }
    lighting = min(lighting + camera.ambient.xyz, vec3<f32>(1.0));
    return vec4<f32>(tex.rgb * lighting, tex.a * camera.ambient.w);
}
