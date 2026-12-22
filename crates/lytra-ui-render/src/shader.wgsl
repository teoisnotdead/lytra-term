// One instanced quad per rectangle or glyph.
//
// kind 0: rectangle filled with `color`, optionally with rounded corners.
// kind 1: glyph: `color` modulated by the coverage stored in the atlas.
// kind 2: glyph with its own colors: the atlas has its red, green, blue and
//         alpha side by side, and `uv` covers the first of them.

struct Globals {
    screen_size: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var atlas_sampler: sampler;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) kind: u32,
    @location(3) local: vec2<f32>,
    @location(4) @interpolate(flat) size: vec2<f32>,
    @location(5) @interpolate(flat) radius: f32,
    @location(6) @interpolate(flat) plane: f32,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vertex: u32,
    @location(0) rect: vec4<f32>,   // x, y, width, height in pixels
    @location(1) uv: vec4<f32>,     // u0, v0, u1, v1 normalized
    @location(2) color: vec4<f32>,
    @location(3) kind: u32,
    @location(4) radius: f32,
) -> VertexOut {
    // Triangle strip corners: (0,0) (1,0) (0,1) (1,1).
    let corner = vec2<f32>(f32(vertex & 1u), f32(vertex >> 1u));
    let pixel = rect.xy + corner * rect.zw;
    let ndc = vec2<f32>(
        pixel.x / globals.screen_size.x * 2.0 - 1.0,
        1.0 - pixel.y / globals.screen_size.y * 2.0,
    );

    var out: VertexOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = mix(uv.xy, uv.zw, corner);
    out.color = color;
    out.kind = kind;
    out.local = corner * rect.zw;
    out.size = rect.zw;
    out.radius = radius;
    out.plane = uv.z - uv.x;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    // Sample unconditionally (uniform control flow), then pick.
    let coverage = textureSampleLevel(atlas, atlas_sampler, in.uv, 0.0).r;
    let next = vec2<f32>(in.plane, 0.0);
    let green = textureSampleLevel(atlas, atlas_sampler, in.uv + next, 0.0).r;
    let blue = textureSampleLevel(atlas, atlas_sampler, in.uv + 2.0 * next, 0.0).r;
    let opacity = textureSampleLevel(atlas, atlas_sampler, in.uv + 3.0 * next, 0.0).r;
    if in.kind == 2u {
        return vec4<f32>(coverage, green, blue, opacity);
    }

    // Rounded-box signed distance, turned into 1px of anti-aliasing.
    let r = min(in.radius, min(in.size.x, in.size.y) * 0.5);
    let q = abs(in.local - in.size * 0.5) - (in.size * 0.5 - vec2<f32>(r));
    let distance = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
    let box_alpha = select(1.0, clamp(0.5 - distance, 0.0, 1.0), r > 0.0);

    let alpha = select(box_alpha, coverage, in.kind == 1u);
    return vec4<f32>(in.color.rgb, in.color.a * alpha);
}
