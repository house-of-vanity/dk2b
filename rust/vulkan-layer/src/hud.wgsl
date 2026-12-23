struct Transform {
    scale: vec2f,
    origin: vec2f,
    opacity: f32,
    srgb: f32,
}
var<push_constant> hud: Transform;
@group(0) @binding(0) var artwork: texture_2d<f32>;
@group(0) @binding(1) var filtering: sampler;

struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
}

@vertex
fn vertex(@location(0) pos: vec2f, @location(1) uv: vec2f, @location(2) tint: vec4f) -> Vertex {
    let color = tint * hud.opacity;
    return Vertex(vec4f(pos * hud.scale + hud.origin, 0., 1.), uv,
                  vec4f(pow(color.rgb, vec3f(2.2)), color.a));
}

@fragment
fn fragment(in: Vertex) -> @location(0) vec4f {
    let color = in.color * textureSample(artwork, filtering, in.uv);
    if hud.srgb > 0. {
        return color;
    }
    return vec4f(pow(color.rgb, vec3f(1. / 2.2)), color.a);
}
