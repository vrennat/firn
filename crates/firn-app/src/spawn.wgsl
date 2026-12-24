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
        // Supply 4 continuous cloud copies per seed to Powder::splat when volume is active.
        let cloud = sub == 0u || (cfg.wind.w > .5 && sub < 4u);
        // A slow glide brushes up a little dust. Only fast, energetic
        // throws sustain a high plume. Avoid a standing cloud along the boots.
        let energy = smoothstep(1.8, 8., length(seed.v.xyz));
        let life = select(.41 + .59 * r.z, .50 + powder * 1.23, cloud);
        if t >= life || t < 0. || random(k + 9472u)>mass {
            dust[i] = Dust(vec4f(0), vec4f(0), vec4f(0));
            return;
        }
        let loft = cfg.wind.z * (.16 + powder * (.40 + .62 * energy));
        let spread = (r - .5) * vec3f(4.1, 3.4, 2.4) * loft;
        let tau = select(.54, .37, cloud);
        let drag = tau * (1. - exp(-t / tau));
        var vel = seed.v.xyz + spread;
        // Dense granular snow skips low. In powder, the turbulent wake
        // carries fines above the ballistic fan, even from a buried edge.
        vel.y = mix(min(1.46, .31*vel.y), vel.y, powder) + loft * select(1.36, 1.13, cloud);
        p = root - cfg.eye.xyz + vel * drag;
        velocity = vel * exp(-t / tau) - vec3f(0., select(10.8, 1.08, cloud) * t, 0.);
        p.y += .032 + powder * .062 - select(5.4, .54, cloud) * t * t;
        p.x += windXZ.x * (t - drag);
        p.z += windXZ.y * (t - drag);
        let fade = (1. - smoothstep(.42, 1., t / life));
        radius = (.0028 + r.y * r.y * .0056) * fade;
        alpha = (.37 + .48*r.x) * (1.-powder*.24) * fade;
        if cloud {
            haze = 1.;
            suspend = cfg.wind.w * step(.45, powder);
            radius = (.178 + min(.47, t) * (.43 + r.x * .94)) * loft;
            alpha = (.012 + .18 * powder) * (.24 + .76 * energy) * fade;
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
        radius *= .56 + .44 * mass;
        alpha *= mass;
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
