// basicEffect_static.vert and basicEffect.frag of the player's install, for the items on the ground: one light and an
// ambient, a tint, an opacity; the colour goes out premultiplied. `direction.w` is 1 for an icon: a flat picture.
struct Input {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) clip_x: vec4<f32>,
    @location(4) clip_y: vec4<f32>,
    @location(5) clip_z: vec4<f32>,
    @location(6) normal_x: vec4<f32>,
    @location(7) normal_y: vec4<f32>,
    @location(8) normal_z: vec4<f32>,
    // rgb: the square's light where the item is, a: the opacity
    @location(9) light: vec4<f32>,
    // rgb: TintColour, a: HueChange
    @location(10) tint: vec4<f32>,
    @location(11) direction: vec4<f32>,
};
struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) @interpolate(flat) light: vec4<f32>,
    @location(3) @interpolate(flat) tint: vec4<f32>,
    @location(4) @interpolate(flat) direction: vec4<f32>,
};
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var image_sampler: sampler;

@vertex
fn vs_main(i: Input) -> Output {
    let p = vec4<f32>(i.position, 1.0);
    var o: Output;
    o.position = vec4<f32>(dot(i.clip_x, p), dot(i.clip_y, p), dot(i.clip_z, p), 1.0);
    o.uv = i.uv;
    o.normal = vec3<f32>(dot(i.normal_x.xyz, i.normal), dot(i.normal_y.xyz, i.normal), dot(i.normal_z.xyz, i.normal));
    o.light = i.light;
    o.tint = i.tint;
    o.direction = i.direction;
    return o;
}

// util/hueShift.glsl
fn hue_shift(rgb: vec3<f32>, offset: f32) -> vec3<f32> {
    let v = max(rgb.r, max(rgb.g, rgb.b));
    let d = v - min(rgb.r, min(rgb.g, rgb.b));
    if (d == 0.0) { return rgb; }
    var h = (rgb.r - rgb.g) / d + 4.0;
    if (v == rgb.r) { h = (rgb.g - rgb.b) / d; } else if (v == rgb.g) { h = (rgb.b - rgb.r) / d + 2.0; }
    h = fract(h / 6.0 + offset);
    let p = abs(fract(vec3<f32>(h) + vec3<f32>(1.0, 2.0 / 3.0, 1.0 / 3.0)) * 6.0 - 3.0);
    return v * mix(vec3<f32>(1.0), clamp(p - 1.0, vec3<f32>(0.0), vec3<f32>(1.0)), d / v);
}

@fragment
fn fs_main(i: Output) -> @location(0) vec4<f32> {
    let texel = textureSample(image, image_sampler, i.uv);
    if (texel.a < 0.01) { discard; }
    var lighting = i.light.rgb;
    var color = texel.rgb;
    if (i.direction.w == 0.0) {
        color = hue_shift(color, i.tint.a);
        let n = normalize(i.normal);
        let d = max(dot(n, normalize(i.direction.xyz)), 0.0);
        // Shader.setLight fades the light by its distance: |(0, 5, -2)| of 5000
        let light = i.light.rgb / 4.0 * 1.5 * (1.0 - 5.3851648 / 5000.0);
        lighting = min(light * d + i.light.rgb * 0.4, vec3<f32>(1.0));
    }
    return vec4<f32>(color * i.tint.rgb * lighting, texel.a) * vec4<f32>(vec3<f32>(i.light.a), i.light.a);
}
