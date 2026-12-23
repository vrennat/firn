@group(2) @binding(0) var<uniform> origin: vec4f;
@group(2) @binding(1) var lit: texture_3d<f32>;
@group(2) @binding(2) var linear: sampler;
@group(2) @binding(3) var depth: texture_depth_multisampled_2d;

@fragment fn march(s: Screen) -> @location(0) vec4f {
    let size = vec3f(textureDimensions(lit)) * .125;
    let v = normalize(s.ray);
    let inv = 1. / (v + vec3f(.000001));
    let a = origin.xyz * inv;
    let b = (origin.xyz + size) * inv;
    let low = min(a, b);
    let high = max(a, b);
    let start = max(max(low.x, low.y), max(.3, low.z));
    let end = min(min(high.x, high.y), high.z);
    if start >= end {
        return vec4f(0);
    }
    let z = textureLoad(depth, vec2i(s.pos.xy * 2.), 0);
    let surface = length(s.ray) * .06 / max(.000001, z);
    if surface < start {
        return vec4f(0);
    }
    let back = pow(saturate(dot(v, frame.sun.xyz)), 5.);
    let stride = .185;
    var fog = vec4f(0);
    let shade = textureSampleLevel(lit, linear, (v * surface - origin.xyz) / size, 0).y;
    let finish = min(surface, end);
    let jitter = hash(floor(s.pos.xy));
    for (var t = start + jitter * stride; t < finish; t += stride) {
        let p = t * v;
        let d = textureSampleLevel(lit, linear, (p - origin.xyz) / size, 0).xy;
        if d.x > .0001 {
            let sun = (1. - d.y * .78) * sunlight(p, vec3f(0, 1, 0));
            let scatter = frame.ambient.xyz * 1.35 + sun * frame.direct.xyz * (.66 + back * 1.19);
            let detail = .48 + .89 * noise((p.xz + frame.eye.xz + p.y) * 3.5);
            fog += vec4f(scatter, 1) * min(1., d.x * (8. * stride) * detail) * (1. - fog.a);
            if fog.a > .98 {
                break;
            }
        }
    }
    fog.a += (1. - fog.a) * shade * .52;
    return fog;
}
