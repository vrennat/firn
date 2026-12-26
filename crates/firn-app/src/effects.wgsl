@group(2) @binding(0) var zbuf: texture_depth_multisampled_2d;

fn readZ(pixel: vec2i) -> f32 {
    let hi = vec2i(textureDimensions(zbuf)) - 1;
    return textureLoad(zbuf, clamp(pixel, vec2i(0), hi), 0);
}

fn project(p: vec3f, size: vec2f) -> vec2f {
    let clip = onScreen(p);
    return (clip.xy / clip.w * vec2f(.5, -.5) + .5) * size;
}

// Whether the sun reaches a point in the air. One look into the finest shadow map that
// holds it is enough: a shaft is the mean of many, and its edges are soft anyway.
fn sunAt(p: vec3f) -> f32 {
    for (var i = 0; i < 3; i++) {
        let q = frame.lights[i] * vec4f(p, 1.);
        if max(abs(q.x), abs(q.y)) < .98 && q.z > 0. && q.z < 1. {
            return textureSampleCompareLevel(shadows, comparison, q.xy * vec2f(.5, -.5) + .5, i, q.z + .0009);
        }
    }
    return 1.;
}

// Half-res depth neighbourhood. Opposite samples cancel a planar slope.
@fragment fn effects(s: Screen) -> @location(0) vec4f {
    let size = vec2f(textureDimensions(zbuf));
    let pixel = vec2i(s.pos.xy * 2.);
    let z = readZ(pixel);
    let d = .06 / max(.00001, z);
    let medium = frame.effects.w > .5;
    let steps = select(8, 4, medium);
    let look = lookAlong(s.at);
    let p = look * d;
    var occlusion = 0.;
    var contact = 0.;
    let jitter = ign(floor(s.pos.xy));
    let radius = clamp(size.y * .068 / d, 1., 22.);
    // Contact shadows are the sun's. Without it a slope that faces away would
    // shade itself, with an edge wherever the snow grid changes its step.
    let sunny = terrainLight(p) * (1. - frame.sun.w);
    if d<36. {
        for (var i = 0; i < steps; i++) {
            let f = (f32(i) + jitter) / f32(steps);
            let dir = vec2f(cos(f * 6.2831853), sin(f * 6.2831853));
            let delta = vec2i(round(dir * radius * (.48 + .52 * fract(f * 3.))));
            let a = readZ(pixel + delta);
            let b = readZ(pixel - delta);
            let valley = (a + b - 2. * z) * d * d / .06;
            occlusion += smoothstep(.004, .06, valley) * (1. - smoothstep(.12, .49, abs(valley)));
            if sunny < .01 {continue;}
            let ray = p + frame.sun.xyz * (.012 + f * .22);
            let hit = readZ(vec2i(project(ray, size)));
            let gap = straight(ray).w - .06 / max(.00001, hit);
            contact += smoothstep(.009, .025, gap) * (1. - smoothstep(.06, .18, gap));
        }
    }
    let towards = pow(saturate(dot(normalize(look), frame.sun.xyz)), 7.);
    let strength = towards * frame.effects.z * saturate(d / 60.) * (1. - frame.sun.w);
    var shafts = 0.;
    // Fully lit air bounds the possible contribution. Avoid walking the
    // cascades for rays whose maximum scatter is below 1/4096 linear.
    if strength > .00024414 {
        let fogRay = look * min(d, 240.);
        for (var i = 0; i < steps; i++) {
            let point = fogRay * ((f32(i) + jitter) / f32(steps));
            shafts += sunAt(point) * (1. - terrainMap(point).x);
        }
        // Clouds are far larger than the piece of air looked at.
        shafts *= cloudShade(fogRay * .5);
    }
    let intensity = 1. - (1. - smoothstep(8., 36., d)) * (frame.effects.x * occlusion + frame.effects.y * sunny * contact) / f32(steps);
    return vec4f(intensity, shafts / f32(steps) * strength, 0., 1.);
}
