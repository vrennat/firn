struct Config {
    eye: vec4f,
    counts: vec4f,
    wind: vec4f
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
    let wind = cfg.wind.x;
    var p = vec3f(0);
    var velocity = vec3f(0.);
    var radius = .02;
    var alpha = .85;
    var haze = 0.;
    var suspend = 0.;
    if i<counts.x * counts.y {
        let seed = seeds[i / counts.y];
        let phase = random(k + 83472u);
        let t = time - seed.a.w + (1. - phase) * seed.lastA.w;
        let along = random(k + 458u);
        let root = mix(mix(seed.lastA.xyz, seed.lastB.xyz, along), mix(seed.a.xyz, seed.b.xyz, along), phase);
        let mass = saturate(sqrt(seed.b.w * 50.));
        let powder = 1. - smoothstep(110., 315., seed.v.w);
        let cloud = i%counts.y == 0u;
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
        velocity = vel * exp(-t / tau) - vec3f(0., 10.8 * t, 0.);
        p.y += .032 + powder * .062 - select(5.4, .54, cloud) * t * t;
        p.x += wind * (t - drag);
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
        if seed.lastB.w > .5 && i%counts.y == 1u {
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
        let flow = vec3f(wind * sin(r.x + 1.) + .43 * cos(time + r.y * 20.), -1.8 - r.y, 1.);
        p = (fract(r + (flow * time - cfg.eye.xyz) / 32.) - .5) * 32.;
        if cloud {
            p.y = cfg.wind.y - cfg.eye.y + .19 + 1.2 * r.x;
            suspend = -1.;
            radius = .44 + r.y;
            haze = 1.;
            alpha = .065;
            p.x += wind * fract(time * .27 + r.y);
        } else {
            radius = .017 + .024 * r.y;
        }
    }
    alpha *= smoothstep(.45, 1.9, length(p)) * mix(1., smoothstep(1.5, 4.3, length(p)), select(0.,1.,haze==1.));
    dust[i] = Dust(vec4f(p, radius), vec4f(alpha, haze, r.x, time), vec4f(velocity, suspend));
}
