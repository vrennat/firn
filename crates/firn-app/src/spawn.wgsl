struct Config {
    eye: vec4f,
    counts: vec4f,
    wind: vec4f,
    windDir: vec4f,
}

struct Seed {
    a: vec4f,
    b: vec4f,
    lastA: vec4f,
    lastB: vec4f,
    v: vec4f
}

struct Dust {
    p: vec4f,
    info: vec4f,
    velocity: vec4f
}

@group(0) @binding(0) var<uniform> cfg: Config;
@group(0) @binding(1) var<storage, read> seeds: array<Seed>;
@group(0) @binding(2) var<storage, read_write> dust: array<Dust>;
@group(0) @binding(3) var<storage, read_write> billboards: array<Dust>;
@group(0) @binding(4) var<storage, read_write> indirect: array<atomic<u32>, 4>;

fn random(k: u32) -> f32 {
    var x = k * 747796405u + 2891336453u;
    x = ((x>>((x>>28u) + 4u))^x) * 277803737u;
    return f32((x>>22u)^x) * 2.3283064e-10;
}

@compute @workgroup_size(64) fn spawn(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    let counts = vec4u(cfg.counts);
    if i >= counts.w {
        return;
    }
    let time = cfg.eye.w;
    let k = select(i / counts.y * 24u + i%counts.y, 18432u + i - counts.x * counts.y, i >= counts.x * counts.y);
    let r = vec3f(random(k * 3u), random(k * 3u + 1u), random(k * 3u + 2u));
    let windXZ = cfg.windDir.xy;
    let windMag = max(length(windXZ), 0.001);
    var p = vec3f(0);
    var velocity = vec3f(0.);
    var radius = .02;
    var alpha = .85;
    var haze = 0.;
    var suspend = 0.;
    if i<counts.x * counts.y {
        let seed = seeds[i / counts.y];
        let sub = i % counts.y;
        let phase = random(k + 83472u);
        let t = time - seed.a.w + (1. - phase) * seed.lastA.w;
        let along = random(k + 458u);
        let root = mix(mix(seed.lastA.xyz, seed.lastB.xyz, along), mix(seed.a.xyz, seed.b.xyz, along), phase);
        let mass = saturate(sqrt(seed.b.w * 50.));
        let powder = 1. - smoothstep(110., 315., seed.v.w);
        // Keep the measured velocity, including its downhill component.
        // Scatter grains along and away from the cutting edge, so carving
        // harder opens the fan without turning a glide into a fountain.
        let edge = seed.a.xyz - seed.b.xyz;
        let axis = edge * inverseSqrt(max(dot(edge, edge), .0001));
        let alongSki = dot(seed.v.xyz, axis) * axis;
        let across = seed.v.xyz - alongSki;
        let energy = smoothstep(.7, 5., length(across));
        // Only powder feeds the volume. In dense snow keep the other
        // samples for grains, even while an earlier cloud is still aloft.
        let volume = cfg.wind.w > .5 && powder > .45;
        let sheets = select(1u, 2u, powder > .45 || energy > .7);
        let cloud = sub < select(sheets, 4u, volume);
        let life = select(.32 + .42 * r.z, .32 + powder * (.55 + .45 * energy), cloud);
        if t >= life || t < 0. || (!cloud && random(k + 9472u) > mass) {
            dust[i] = Dust(vec4f(0), vec4f(0), vec4f(0));
            return;
        }

        // Closed form of Spray::step with the same density-dependent
        // air resistance. Fines settle more slowly and follow the wind.
        let grainTau = .12 + .9 * min(seed.v.w / 500., 1.);
        let tau = select(grainTau, mix(.32, .19, powder), cloud);
        let fall = select(9.81, mix(6., 1.6, powder), cloud);
        let terminal = vec3f(windXZ.x, -fall * tau, windXZ.y);
        let decay = exp(-t / tau);
        let drag = tau * (1. - decay);
        let fan = cfg.wind.z * (r.y - .5);
        let scatter = axis * (random(k + 3378u) - .5) * min(4., length(across) * .5);
        let vel = alongSki * (.82 + .36 * r.x) + across * (1. + .82 * fan) + scatter
            + vec3f(0., (r.z - .5) * (.34 + .7 * powder), 0.);
        p = root - cfg.eye.xyz + vel * drag + terminal * (t - drag);
        velocity = mix(terminal, vel, decay);
        let fade = 1. - smoothstep(.28, 1., t / life);
        radius = (.004 + r.y * r.y * .007) * fade;
        alpha = (.42 + .44 * r.x) * fade;
        if cloud {
            haze = 1.;
            suspend = select(0., 1., volume);
            radius = (.09 + min(.55, t) * (.29 + r.x * .53)) * cfg.wind.z;
            alpha = select(.06 + .15 * energy + .10 * powder, .012 + .15 * powder, volume)
                * (.36 + .64 * energy) * fade;
        }
        // Allocate one coarse fragment per compact impact amongst
        // the fines. Gravity, not suspension, brings it back down.
        if seed.lastB.w > .5 && sub == 4u {
            haze = 2.;
            let kick = seed.v.xyz + (r-.5)*vec3f(3.,1.8,3.) + vec3f(0.,1.45,0.);
            p = root - cfg.eye.xyz + kick * (.92*(1.-exp(-t/.92)));
            p.y -= 4.905*t*t;
            radius = (.016 + .039*r.z*r.z)*fade;
            alpha = fade;
        }
        // Grains have already been sampled in proportion to mass.
        // Keep the few that survive a light carve visible at a distance.
        radius *= .65 + .35 * mass;
        if !cloud {
            radius *= 1. + .53 * energy * (1. - powder);
        }
        alpha *= select(.45 + .55 * mass, mass, cloud);
    } else {
        let cloud = i >= counts.x * counts.y + counts.z;
        let swirl = vec2f(cos(time * 0.7 + r.y * 20.), sin(time * 0.6 + r.x * 17.)) * 0.45;
        let flow = vec3f(windXZ.x * (.7 + .4 * sin(r.x + 1.)) + swirl.x, -1.65 - r.y * 0.9, windXZ.y * (.7 + .4 * cos(r.z + 1.)) + swirl.y);
        if cloud {
            p = (fract(r + (flow * time - cfg.eye.xyz) / 32.) - .5) * 32.;
            p.y = cfg.wind.y - cfg.eye.y + .19 + 1.2 * r.x;
            suspend = -1.;
            radius = .36 + r.y * .78;
            haze = 1.;
            alpha = .06;
            let gust = fract(time * .27 + r.y);
            p.x += windXZ.x * gust;
            p.z += windXZ.y * gust;
            velocity = vec3f(windXZ.x, 0.0, windXZ.y) * (6.0 / windMag);
        } else {
            // Two depth layers: near sharp flakes (16 m) and mid soft flakes (36 m).
            let nearLayer = (i & 1u) == 0u;
            let box = select(36., 16., nearLayer);
            p = (fract(r + (flow * time - cfg.eye.xyz) / box) - .5) * box;
            radius = select(.006 + .006 * r.y, .004 + .0045 * r.y, nearLayer);
            alpha = select(.52, .74, nearLayer);
            velocity = flow;
        }
    }
    alpha *= smoothstep(.45, 1.9, length(p)) * mix(1., smoothstep(1.5, 4.3, length(p)), select(0.,1.,haze==1.));
    let out = Dust(vec4f(p, radius), vec4f(alpha, haze, r.x, time), vec4f(velocity, suspend));
    dust[i] = out;
    if radius >= 0.00001 && suspend <= 0.5 && alpha > 0.001 {
        let slot = atomicAdd(&indirect[1], 1u);
        billboards[slot] = out;
    }
}
