struct Options {
    bloom: vec4f,
    film: vec4f,
    output: vec4f,
    sun: vec4f,
    previous: mat4x4f,
    dof: vec4f,
}

@group(0) @binding(0) var<uniform> cfg: Options;
@group(0) @binding(1) var linear: sampler;
@group(0) @binding(2) var source: texture_2d<f32>;
@group(0) @binding(3) var glow: texture_2d<f32>;
@group(0) @binding(4) var effects: texture_2d<f32>;
@group(0) @binding(5) var depth: texture_depth_multisampled_2d;

// Compact the HDR gamut to a unit cube. Bake only when grading
// controls change, using half floats so dark blues survive interpolation.
@group(0) @binding(6) var film: texture_3d<f32>;
@group(0) @binding(7) var cube: texture_storage_3d<rgba16float, write>;

@compute @workgroup_size(4, 4, 4) fn develop(@builtin(global_invocation_id) id: vec3u) {
    let u = vec3f(id) / 31.;
    var c = u / max(1. - u, vec3f(.02));
    c = mix(vec3f(dot(c, vec3f(.23, .68, .09))), c, cfg.film.y);
    c = pow(max(c, vec3f(0)), vec3f(clamp(cfg.film.z, .1, 3.)));
    c = c * (1. + .29 * c) / (.94 + .71 * c + .29 * c * c);
    textureStore(cube, vec3i(id), vec4f(c, 1));
}

struct Quad {
    @builtin(position) p: vec4f,
    @location(0) uv: vec2f
}

@vertex fn screen(@builtin(vertex_index) i: u32) -> Quad {
    let st = vec2f(f32(i&1u), f32(i>>1u)) * 2.;
    return Quad(vec4f(st * vec2f(2., -2.) + vec2f(-1, 1), 0., 1.), st);
}

fn sampleColor(p: vec2f) -> vec3f {
    return textureSampleLevel(source, linear, p, 0).rgb;
}

fn blur(p: vec2f, r: f32) -> vec3f {
    let t = r / vec2f(textureDimensions(source));
    let u = t * vec2f(1, -1);
    return .25 * (sampleColor(p + t) + sampleColor(p - t) + sampleColor(p + u) + sampleColor(p - u));
}

@fragment fn bright(q: Quad) -> @location(0) vec4f {
    let c = sampleColor(q.uv);
    let m = max(max(c.x, c.y), c.z);
    return vec4f(c * saturate((m - cfg.bloom.x) / max(.001, m)), 1);
}

@fragment fn down(q: Quad) -> @location(0) vec4f {
    return vec4f(blur(q.uv, .6 * cfg.bloom.w), 1);
}

@fragment fn up(q: Quad) -> @location(0) vec4f {
    return vec4f(blur(q.uv, .66 * cfg.bloom.w) * .79, 1);
}

@fragment fn grade(q: Quad) -> @location(0) vec4f {
    let size = vec2f(textureDimensions(source));
    let texel = vec2i(q.uv * size);
    let z = textureLoad(depth, texel, 0);
    let reproject = cfg.previous * vec4f(q.uv * vec2f(2, -2) + vec2f(-1, 1), z, 1.);
    let prev = reproject.xy / max(.001, reproject.w) * vec2f(.5, -.5) + .5;
    // A centered exposure of at most half a display interval. The subject
    // travels with the camera, so depth reprojection is invalid on the rig.
    let center = textureSampleLevel(source, linear, q.uv, 0);
    let travel = (prev - q.uv) * size * clamp(cfg.output.y, 0., .5);
    let span = length(travel);
    var c = center.rgb;
    if cfg.dof.y > 0.001 && cfg.output.w <= 0.5 {
        let focus = cfg.dof.x;
        let lin_d = 0.06 / max(z, 1e-5);
        let coc = clamp(abs(lin_d - focus) / max(lin_d, 0.5) * cfg.dof.y, 0.0, 6.0);
        if coc > 0.4 {
            var acc = c;
            var wsum = 1.0;
            for (var i = 0; i < 8; i++) {
                let a = f32(i) * 2.3999632;
                let r = sqrt((f32(i) + 0.5) / 8.0) * coc;
                let off = vec2f(cos(a), sin(a)) * r / size;
                let uv = clamp(q.uv + off, vec2f(0.0), vec2f(1.0));
                let tz = textureLoad(depth, clamp(vec2i(uv * size), vec2i(0), vec2i(size) - 1), 0);
                let td = 0.06 / max(tz, 1e-5);
                let tcoc = clamp(abs(td - focus) / max(td, 0.5) * cfg.dof.y, 0.0, 6.0);
                // Prevent blurred background from bleeding across an in-focus foreground edge.
                let w = select(saturate(tcoc / max(coc, 0.5)), 1.0, td < lin_d);
                acc += textureSampleLevel(source, linear, uv, 0).rgb * w;
                wsum += w;
            }
            c = acc / wsum;
        }
    } else if center.a > .99 && span > .75 && reproject.w > 0. {
        let stride = travel * min(.20, 2. / span) / size;
        for (var k = -2; k <= 2; k++) {
            if k != 0 {
                let tap = textureSampleLevel(source, linear, q.uv + stride * f32(k), 0);
                c += (tap.rgb - center.rgb) * (.20 * smoothstep(.75, 1.5, span) * step(.99, tap.a));
            }
        }
    }
    let ao = textureSampleLevel(effects, linear, q.uv, 0).xy;
    if cfg.output.w > .5 {
        c = textureLoad(source, texel, 0).rgb;
    }
    c = c * ao.x + ao.y * vec3f(1., .73, .43);
    let sun = cfg.sun.xy / max(.001, cfg.sun.w) * vec2f(.5, -.5) + .5;
    let energy = textureSampleLevel(glow, linear, clamp(sun, vec2f(0), vec2f(1)), 0).r;
    if cfg.sun.w > 0. && all(sun > vec2f(0)) && all(sun < vec2f(1)) {
        let ghost = (q.uv - .5 + (sun - .5) * .46) * vec2f(size.x / size.y, 1.);
        let ring = abs(length(ghost) - .092);
        c += cfg.output.z * saturate(energy * .3) * (vec3f(.23, .63, 1.) * exp(-ring * 140.) + vec3f(1., .36, .09) * exp(-dot(ghost, ghost) * 260.));
    }
    let b = textureSample(glow, linear, q.uv).rgb;
    var rays = vec3f(0);
    // Pair adjacent streak taps using bilinear weights.
    for (var i = 0; i < 3; i++) {
        let t = array<f32,3>(1.3333333,3.4285714,5.)[i] / vec2f(textureDimensions(glow));
        let dx = t * vec2f(1., .1);
        let dy = t * vec2f(-.1, 1.);
        rays += (textureSampleLevel(glow, linear, q.uv + dx, 0).rgb + textureSampleLevel(glow, linear, q.uv - dx, 0).rgb +
            textureSampleLevel(glow, linear, q.uv + dy, 0).rgb + textureSampleLevel(glow, linear, q.uv - dy, 0).rgb) * array<f32,3>(.30,.1166667,.04)[i];
    }
    c += cfg.bloom.y * b + rays * cfg.bloom.z;
    let d = q.uv - .5;
    c *= cfg.film.x * (1. - cfg.film.w * dot(d, d));
    c = max(c, vec3f(0.));
    c = textureSampleLevel(film, linear, (31. * c / (1. + c) + .5) / 32., 0).xyz;
    if cfg.output.w > .5 {
        let xy = vec2u(texel)&vec2u(3);
        let threshold = array<f32, 16>(0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5)[xy.y * 4u + xy.x] / 16.;
        c = floor(c * 31. + threshold) / 31.;
    }
    if cfg.output.x < .5 {
        c = pow(c, vec3f(.45455));
    }
    return vec4f(c, 1);
}
