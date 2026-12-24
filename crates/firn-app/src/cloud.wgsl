@group(2) @binding(0) var<uniform> origin: vec4f;
@group(2) @binding(1) var lit: texture_3d<f32>;
@group(2) @binding(2) var linear: sampler;
@group(2) @binding(3) var depth: texture_depth_multisampled_2d;

@group(2) @binding(4) var<storage,read> bounds:array<vec4u,2>;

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
    // Shadow can fall outside the occupied volume. Retain that sample
    // even when the ray misses the plume entirely.
    let shade = textureSampleLevel(lit, linear, (v * surface - origin.xyz) / size, 0).y;
    let near=(origin.xyz+size-.125*vec3f(bounds[0].xyz))*inv;
    let far=(origin.xyz+.125*vec3f(bounds[1].xyz))*inv;
    let first=min(near,far);
    let last=max(near,far);
    let enter=max(start,max(first.x,max(first.y,first.z)));
    let finish = min(surface, end);
    let leave=min(finish,min(last.x,min(last.y,last.z)));
    if bounds[1].x==0u || enter>=leave {
        return vec4f(0.,0.,0.,shade*.31);
    }
    let back = pow(saturate(dot(v, frame.sun.xyz)), 5.);
    let stride = .197;
    var fog = vec4f(0);

    let jitter = .37 + .26*hash(floor(s.pos.xy));
    // Evaluate terrain lighting at the plume's depth, independently of
    // ray jitter. Avoid a binary shadow change on the first occupied voxel.
    let visibility = sunlight(v*clamp(length(origin.xyz+size*.5),start,finish),vec3f(0,1,0));
    // Keep the original sampling phase as the bounds expand or shrink.
    let initial=start+jitter*stride;
    let skip=max(0.,floor((enter-initial)/stride));
    for (var t = initial+skip*stride; t < leave; t += stride) {
        let p = t * v;
        let d = textureSampleLevel(lit, linear, (p - origin.xyz) / size, 0).xy;
        if d.x > .0001 {
            let sun = (1. - d.y * .63) * (.12+.88*visibility);
            let scatter = frame.ambient.xyz * 1.19 + vec3f(.077,.085,.098) + sun * frame.direct.xyz * (.79 + back * .40);
            let q = (p.xz + frame.eye.xz + p.y*vec2f(-.7,.49)) * 2.5;
            let eddy = noise(q)+.45*noise(q*2.76);
            let detail = .19+1.82*smoothstep(.43,1.06,eddy);
            let core = smoothstep(.065,.32,d.x);
            let light = scatter * (.80+.23*eddy+core*(.28+.12*back));
            // Open a little more of the near wake when chasing through
            // the powder. Keep the full density beyond the skier.
            let wake=smoothstep(2.6,5.3,t);
            fog += vec4f(light, 1) * min(1., d.x * (8. * stride) * detail * wake) * (1. - fog.a);
            if fog.a > .98 {
                break;
            }
        }
    }
    fog.a += (1. - fog.a) * shade * .31;
    return fog;
}
