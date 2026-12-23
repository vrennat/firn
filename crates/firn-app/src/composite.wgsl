@group(0) @binding(0) var fog: texture_2d<f32>;
@group(0) @binding(1) var linear: sampler;

struct Pixel {
    @builtin(position) p: vec4f,
    @location(0) uv: vec2f
}

@vertex fn screen(@builtin(vertex_index) i: u32) -> Pixel {
    let st = vec2f(f32(i&1u), f32(i>>1u)) * 2.;
    return Pixel(vec4f(st * vec2f(2., -2.) + vec2f(-1, 1), 0., 1.), st);
}

@fragment fn composite(s: Pixel) -> @location(0) vec4f {
    return textureSample(fog, linear, s.uv);
}
