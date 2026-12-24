// Where every piece of thrown snow is now. Each parcel of the simulation is
// spread into copies: ragged lumps of the sheet, solid clumps, fine crystals
// and grains. All fall under gravity and slow in the air. Nothing rises on its
// own and nothing hangs still, which is what tells snow from smoke.
struct Config {
    eye: vec4f,
    counts: vec4f,
    wind: vec4f,
    windDir: vec4f,
}

// See `Burst::seed`.
struct Seed {
    a: vec4f,
    b: vec4f,
    lastA: vec4f,
    lastB: vec4f,
    v: vec4f,
    shares: vec4f,
    sizes: vec4f,
    throwing: vec4f,
    more: vec4f,
    normal: vec4f,
}

struct Flake {
    // Relative to the eye, and the radius.
    p: vec4f,
    // Coverage, kind (its fraction is wetness), a random number, crumbled 0 to 1.
    info: vec4f,
    // Velocity and glitter.
    v: vec4f,
}

const GRAIN = 0.;
const LUMP = 1.;
const CLUMP = 2.;
const CRYSTAL = 3.;
const WIND = 4.;
const SNOWFALL = 5.;

@group(0) @binding(0) var<uniform> cfg: Config;
@group(0) @binding(1) var<storage, read> seeds: array<Seed>;
@group(0) @binding(2) var<storage, read_write> lumps: array<Flake>;
@group(0) @binding(3) var<storage, read_write> grains: array<Flake>;
// Two indirect draws of six vertices: lumps with clumps, then the rest.
@group(0) @binding(4) var<storage, read_write> indirect: array<atomic<u32>, 8>;

fn random(k: u32) -> f32 {
    var x = k * 747796405u + 2891336453u;
    x = ((x>>((x>>28u) + 4u))^x) * 277803737u;
    return f32((x>>22u)^x) * 2.3283064e-10;
}

fn random3(k: u32) -> vec3f {
    return vec3f(random(k * 3u), random(k * 3u + 1u), random(k * 3u + 2u));
}

fn emit(f: Flake) {
    // Snow against the lens would cover the screen.
    let near = length(f.p.xyz);
    let big = f.info.y >= LUMP && f.info.y < CRYSTAL;
    var flake = f;
    flake.info.x *= select(smoothstep(.6, 2.2, near), smoothstep(1.1, 2.8, near), big);
    if flake.p.w < .00001 || flake.info.x <= .02 {
        return;
    }
    if big {
        let slot = atomicAdd(&indirect[1], 1u);
        if slot < arrayLength(&lumps) {
            lumps[slot] = flake;
        } else {
            atomicSub(&indirect[1], 1u);
        }
    } else {
        grains[atomicAdd(&indirect[5], 1u)] = flake;
    }
}

fn thrown(i: u32, copies: u32) {
    let seed = seeds[i / copies];
    let sub = i % copies;
    let k = i / copies * 64u + sub;
    let r = random3(k);
    // Little snow fills few copies.
    let load = seed.b.w;
    if random(k + 9472u) > load {
        return;
    }
    let phase = random(k + 83472u);
    let t = cfg.eye.w - seed.a.w + (1. - phase) * seed.lastA.w;
    if t < 0. {
        return;
    }
    let role = (f32(sub) + .5) / f32(copies);
    var kind = GRAIN;
    if role < seed.shares.x {
        kind = LUMP;
    } else if role < seed.shares.y {
        kind = CLUMP;
    } else if role < seed.shares.z {
        kind = CRYSTAL;
    }
    // A sheet needs a heavy cut. A light one throws single grains.
    if kind == LUMP && random(k + 5381u) > load {
        kind = GRAIN;
    }
    // A body breaks the snow into pieces rather than cutting it to grains.
    let impact = seed.lastB.w > .5;
    if impact && kind == GRAIN && r.z < .6 {
        kind = select(CLUMP, LUMP, r.x < load);
    }

    let along = random(k + 458u);
    let root = mix(mix(seed.lastA.xyz, seed.lastB.xyz, along), mix(seed.a.xyz, seed.b.xyz, along), phase);
    let edge = seed.a.xyz - seed.b.xyz;
    let axis = edge * inverseSqrt(max(dot(edge, edge), .0001));
    let alongSki = dot(seed.v.xyz, axis) * axis;
    let across = seed.v.xyz - alongSki;
    let push = length(across);
    let lift = dot(across, seed.normal.xyz);
    let aside = across - lift * seed.normal.xyz;
    // Snow from low on the edge leaves slow and flat, from high on it fast and
    // steep. One smooth law over `high` makes a sheet that curls, where random
    // speeds would make a cloud.
    let high = fract(f32(sub) * .61803 + random(i / copies + 7717u) + .22 * r.x);
    let jitter = (r - .5) * 2.;
    let fan = seed.throwing.x;
    var v = alongSki * (.82 + .36 * r.x) + aside * (1.1 + fan * (high - .5));
    v += seed.normal.xyz * lift * seed.throwing.y * cfg.wind.z * mix(.25, 1.2, high);
    v += jitter * (push * seed.throwing.z + .12 + seed.more.z);
    if impact {
        // A body bursts the snow outward all round.
        v += vec3f(jitter.x, .55 * abs(jitter.y), jitter.z) * push * .6;
    }

    // Exact path under gravity with linear drag.
    let big = kind == CLUMP;
    var tau = seed.sizes.w;
    var life = seed.more.y * (.65 + .7 * r.z);
    var radius = seed.sizes.z * (.55 + 1.25 * r.y * r.y);
    var cover = 1.;
    if kind == LUMP {
        // The body of the sheet keeps its shape, slows with the grains round it
        // and is gone first.
        tau *= .9;
        life = seed.sizes.x * (.7 + .6 * r.z) * mix(.75, 1.15, load);
        radius = seed.shares.w * seed.v.w * (.55 + .9 * r.y) * (.75 + .55 * saturate(t / life));
    } else if kind == CLUMP {
        tau = max(tau * 2.2, .8);
        life = 1.5;
        radius = seed.sizes.y * (.45 + 1.5 * r.y * r.y);
    } else if kind == CRYSTAL {
        // Dust stops at once, then sinks behind the skier.
        tau = .05 + .035 * r.z;
        life = 1.1 * (.5 + .8 * r.x);
        radius *= .62;
        cover = .85;
    }
    if t >= life {
        return;
    }
    let wind = vec3f(cfg.windDir.x, 0., cfg.windDir.y) * select(.5, 1., kind == CRYSTAL);
    let terminal = wind - vec3f(0., 9.81 * tau, 0.);
    let decay = exp(-t / tau);
    let drag = tau * (1. - decay);
    let start = root - cfg.eye.xyz + vec3f(0., select(0., .34 * high * high * saturate(push), kind == CRYSTAL), 0.);
    let p = start + v * drag + terminal * (t - drag);
    let velocity = mix(terminal, v, decay);
    let age = t / life;
    // Grains thin out by number, not by turning to grey glass.
    if kind != LUMP && random(k + 2221u) < smoothstep(.45, 1., age) {
        return;
    }
    let glitter = seed.throwing.w;
    let wet = min(seed.more.x, .98) * .5;
    emit(Flake(vec4f(p, radius), vec4f(cover, kind + wet, r.x, age), vec4f(velocity, glitter)));
}

@compute @workgroup_size(64) fn spawn(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    let counts = vec4u(cfg.counts);
    if i >= counts.w {
        return;
    }
    if i < counts.x * counts.y {
        thrown(i, counts.y);
        return;
    }
    let k = 65536u + i - counts.x * counts.y;
    let r = random3(k);
    let time = cfg.eye.w;
    let wind = vec3f(cfg.windDir.x, 0., cfg.windDir.y);
    if i >= counts.x * counts.y + counts.z {
        // Snow the wind drags along the ground, in ribbons. The vertex shader
        // puts it on the surface.
        let speed = 1.5 + 1.1 * r.z;
        let box = 30.;
        var p = (fract(r + (wind * speed * time - cfg.eye.xyz) / box) - .5) * box;
        p.y = r.y * r.y;
        emit(Flake(vec4f(p, .0028 + .0026 * r.x), vec4f(.8, WIND, r.x, r.z), vec4f(wind * speed, .35)));
        return;
    }
    // Two depth layers: near sharp flakes (16 m) and mid soft flakes (36 m).
    let swirl = vec2f(cos(time * 0.7 + r.y * 20.), sin(time * 0.6 + r.x * 17.)) * 0.45;
    let flow = vec3f(wind.x * (.7 + .4 * sin(r.x + 1.)) + swirl.x, -1.65 - r.y * 0.9, wind.z * (.7 + .4 * cos(r.z + 1.)) + swirl.y);
    let nearLayer = (i & 1u) == 0u;
    let box = select(36., 16., nearLayer);
    let p = (fract(r + (flow * time - cfg.eye.xyz) / box) - .5) * box;
    let radius = select(.006 + .006 * r.y, .004 + .0045 * r.y, nearLayer);
    emit(Flake(vec4f(p, radius), vec4f(select(.52, .74, nearLayer), SNOWFALL, r.x, 0.), vec4f(flow, 0.)));
}
