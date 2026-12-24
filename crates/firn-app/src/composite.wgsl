@group(0) @binding(0) var fog: texture_2d<f32>;
@group(0) @binding(1) var linear: sampler;
@group(0) @binding(2) var depth: texture_depth_multisampled_2d;

struct Pixel {
    @builtin(position) p: vec4f,
    @location(0) uv: vec2f
}

@vertex fn screen(@builtin(vertex_index) i: u32) -> Pixel {
    let st = vec2f(f32(i&1u), f32(i>>1u)) * 2.;
    return Pixel(vec4f(st * vec2f(2., -2.) + vec2f(-1, 1), 0., 1.), st);
}

// 4-tap depth-aware bilateral upsample prevents half-res powder clouds from
// bleeding bright halos across the skier's dark silhouette.
@fragment fn composite(s: Pixel) -> @location(0) vec4f {
    let fullSize = vec2i(textureDimensions(depth));
    let halfSize = vec2i(textureDimensions(fog));
    let fullPx = clamp(vec2i(s.uv * vec2f(fullSize)), vec2i(0), fullSize - 1);
    let zFull = textureLoad(depth, fullPx, 0);
    let coord = s.uv * vec2f(halfSize) - 0.5;
    let base = vec2i(floor(coord));
    let f = fract(coord);
    var acc = vec4f(0.);
    var wsum = 0.;
    for (var j = 0; j < 2; j++) {
        for (var i = 0; i < 2; i++) {
            let hp = clamp(base + vec2i(i, j), vec2i(0), halfSize - 1);
            let bil = select(1. - f.x, f.x, i == 1) * select(1. - f.y, f.y, j == 1);
            let zHalf = textureLoad(depth, clamp(hp * 2, vec2i(0), fullSize - 1), 0);
            let w = bil * exp(-abs(zFull - zHalf) * 180.0);
            acc += textureLoad(fog, hp, 0) * w;
            wsum += w;
        }
    }
    if wsum < 1e-4 {
        return textureSampleLevel(fog, linear, s.uv, 0.);
    }
    return acc / wsum;
}
