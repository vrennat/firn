// Where every piece of thrown snow is now, and how much light reaches it. Each
// parcel of the simulation is spread into copies: soft puffs, which together are
// the body of the spray, a few clods, and grains. All fall under gravity and slow
// in the air. Nothing rises on its own and nothing hangs still, which is what
// tells snow from smoke.
struct Config {
    eye: vec4f,
    counts: vec4f,
    // Flake scale, gust strength, spray persistence and squall strength.
    wind: vec4f,
    // Mean wind and integrated flake displacement (east, south).
    windDir: vec4f,
    // The skier's hip and head from the eye. head.w is the radius in
    // metres around this line where the snow in front thins out.
    hip: vec4f,
    head: vec4f,
    // Unit vectors: to the sun, and the way the camera looks.
    sun: vec4f,
    ahead: vec4f,
    // How fast the skier goes.
    ride: vec4f,
    waves: array<vec4f, 4>,
}

// See `Burst::seed`.
struct Seed {
    a: vec4f,
    b: vec4f,
    lastA: vec4f,
    // w is 1 for an impact, 0 for ordinary spray, negative for the
    // share that rides on top of the leading end.
    lastB: vec4f,
    v: vec4f,
    shares: vec4f,
    sizes: vec4f,
    throwing: vec4f,
    more: vec4f,
    normal: vec4f,
}

struct Puff {
    // Relative to the eye, and the radius.
    p: vec4f,
    // Optical depth through the middle, a random number, age 0 to 1, wetness.
    info: vec4f,
    // Half of its length, and the share of the sky that reaches it.
    v: vec4f,
    // Outward from the body of the spray, shorter inside it, and the share of
    // the sun that gets through the spray. That is below 0 if the camera cannot see it.
    light: vec4f,
}

struct Flake {
    // Relative to the eye, and the radius.
    p: vec4f,
    // Coverage, kind (its fraction is wetness), a random number, time aloft.
    info: vec4f,
    // Velocity and glitter.
    v: vec4f,
}

// How thick the spray is around the skier, in cells that lean with the slope.
struct Grid {
    // The low corner from the eye, and the side of a cell, m.
    corner: vec4f,
    // xy: slope. z: powder transport is live. w: High tier.
    lean: vec4f,
    cells: array<atomic<u32>>,
}

const GRAIN = 0.;
const PUFF = 1.;
const CLOD = 2.;
const DUST = 3.;
const SNOWFALL = 5.;
const SIDE = vec3i(64, 32, 64);
// Cells count optical depth for each metre, times this.
const FIXED = 256.;
const BINS = 256u;
// Radius over distance from where on puffs near the lens are left out.
const BROAD = .055;
// Optical depth below which only some puffs are drawn.
const FAINT = .052;
// Puffs in a finger of thrown snow.
const STEPS = 4.;
// How far thrown snow stays packed, m, and how much of it a puff still shows after that.
const PACKED = .2;
const VEIL = .045;
// Optical depth of the finest snow that hangs in the air.
const HAZE = .05;
// Optical depth that hides what is behind it.
const BURIED = 3.;

@group(0) @binding(0) var<uniform> cfg: Config;
@group(0) @binding(1) var<storage, read> seeds: array<Seed>;
@group(0) @binding(2) var<storage, read_write> puffs: array<Puff>;
@group(0) @binding(3) var<storage, read_write> grains: array<Flake>;
// Two indexed draws of a square, five numbers each: puffs, then the rest.
@group(0) @binding(4) var<storage, read_write> indirect: array<atomic<u32>, 10>;
@group(0) @binding(5) var<storage, read_write> grid: Grid;
@group(0) @binding(6) var<storage, read_write> bins: array<atomic<u32>, 256>;
@group(0) @binding(7) var<storage, read_write> order: array<u32>;

fn random(k: u32) -> f32 {
    var x = k * 747796405u + 2891336453u;
    x = ((x>>((x>>28u) + 4u))^x) * 277803737u;
    return f32((x>>22u)^x) * 2.3283064e-10;
}

fn random3(k: u32) -> vec3f {
    return vec3f(random(k * 3u), random(k * 3u + 1u), random(k * 3u + 2u));
}

fn noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3. - 2. * f);
    let c = vec2u(vec2i(i));
    let at = vec4u(c.x, c.x + 1u, c.x, c.x + 1u) * 7919u + vec4u(c.y, c.y, c.y + 1u, c.y + 1u) * 104729u;
    return mix(mix(random(at.x), random(at.y), u.x), mix(random(at.z), random(at.w), u.x), u.y);
}

// Air::at at takeoff. The phases are relative to this eye, now. Take
// the waves back by the age of this piece, even on a seek. The wind
// at the skier a second later must not drag the whole cloud with it.
fn atLaunch(root: vec2f, age: f32) -> vec3f {
    let mean = cfg.windDir.xy;
    let strength = cfg.wind.y;
    if strength == 0. {return vec3f(mean.x, 0., mean.y) * cfg.wind.w;}
    let back = mean * max(1., 2.5 / max(.001, length(mean)));
    let p = root - cfg.eye.xz + back * age;
    var sum = 0.;
    var turn = 0.;
    for (var i = 0; i < 4; i++) {
        let w = cfg.waves[i];
        let phase = dot(w.xy, p) + w.z;
        sum += w.w * sin(phase);
        if i == 1 || i == 2 {turn += w.w * cos(phase);}
    }
    turn *= .5 * strength;
    let v = (mean * cos(turn) + vec2f(-mean.y, mean.x) * sin(turn))
        * (1. + strength * (sum + .5 * sum * sum));
    return vec3f(v.x, 0., v.y) * cfg.wind.w;
}

// Snow between the camera and the skier is drawn thin, so that the player always
// sees what the skier does. The legs may go under.
fn open(p: vec3f) -> f32 {
    let middle = (cfg.hip.xyz + cfg.head.xyz) * .5;
    let reach = length(middle);
    let near = dot(p, middle) / max(reach, .01);
    if near <= .05 || near > reach + .1 {
        return 1.;
    }
    let q = p * reach / near;
    let spine = cfg.head.xyz - cfg.hip.xyz;
    let along = saturate(dot(q - cfg.hip.xyz, spine) / max(dot(spine, spine), .01));
    return smoothstep(cfg.head.w, 1.35 * cfg.head.w + .4, length(q - cfg.hip.xyz - spine * along));
}

fn cell(at: vec3i) -> u32 {
    return u32(at.x + SIDE.x * (at.y + SIDE.y * at.z));
}

fn inGrid(p: vec3f) -> vec3f {
    var q = p - grid.corner.xyz;
    q.y -= dot(grid.lean.xy, q.xz);
    return q / grid.corner.w - .5;
}

// Adds a puff to the cells around its middle.
fn thicken(p: vec3f, area: f32, depth: f32) {
    let q = inGrid(p);
    let low = vec3i(floor(q));
    let t = q - floor(q);
    let side = grid.corner.w;
    let amount = 3.1 * depth * area / (side * side * side);
    for (var k = 0; k < 8; k++) {
        let step = vec3i(k & 1, (k>>1) & 1, k>>2);
        let at = low + step;
        if any(at < vec3i(0)) || any(at >= SIDE) {
            continue;
        }
        let w = mix(1. - t, t, vec3f(step));
        atomicAdd(&grid.cells[cell(at)], u32(amount * w.x * w.y * w.z * FIXED + .5));
    }
}

fn thick(p: vec3f) -> f32 {
    let q = inGrid(p);
    let low = vec3i(floor(q));
    let t = q - floor(q);
    var sum = 0.;
    for (var k = 0; k < 8; k++) {
        let step = vec3i(k & 1, (k>>1) & 1, k>>2);
        let at = low + step;
        if any(at < vec3i(0)) || any(at >= SIDE) {
            continue;
        }
        let w = mix(1. - t, t, vec3f(step));
        sum += f32(atomicLoad(&grid.cells[cell(at)])) * w.x * w.y * w.z;
    }
    return sum / FIXED;
}

// Near the lens a few puffs cover the picture, and all the others would be painted over them
// again and again. The broader one looks, the fewer are drawn; the light still counts them.
fn few(p: vec3f, r: f32) -> f32 {
    let broad = BROAD * length(p) / r;
    return min(1., broad * broad);
}

// Share of the snow at a point that is drawn. Against the lens it would cover the screen.
fn clear(p: vec3f) -> f32 {
    return smoothstep(.7, 2.4, length(p)) * mix(.05, 1., open(p));
}

// A puff of radius `r`, drawn out by `half` to both ends.
fn soft(p: vec3f, r: f32, depth: f32, info: vec3f, half: vec3f, carried: f32, loose: f32, velocity: vec3f, phase: f32) {
    let long = length(half);
    let area = r * (r + long);
    thicken(p, area, depth);
    // Keep the packed ribbons, turn part of the breaking sheet into fines.
    // Fade the exchange out before the edge of the local volume.
    var lifted = 0.;
    if loose > 0. {
        let q = inGrid(p);
        let edge = min(q, vec3f(SIDE - vec3i(1)) - q);
        lifted = loose * smoothstep(1., 4., min(edge.x, min(edge.y, edge.z)));
        let density = 3.1 * area * depth * lifted / pow(grid.corner.w, 3.);
        if density > .002 {
            entrain(q, velocity, density, .17 * density);
        }
    }
    // Of faint ones a few stand for the rest as well.
    // A curling lip can cross the ski tips at arm's length.
    let visible = mix(clear(p), smoothstep(.54, 1.67, length(p)) * mix(.05, 1., open(p)), carried);
    let faint = depth * (1. - lifted) * visible;
    let seen = max(faint, FAINT) * saturate(6. * few(p, sqrt(area)) * min(1., faint / FAINT) - 5. * fract(info.x * 61.7 + phase));
    if seen <= .01 || dot(p, cfg.ahead.xyz) < -r - long {
        return;
    }
    let slot = atomicAdd(&indirect[1], 1u);
    if slot < arrayLength(&puffs) {
        puffs[slot] = Puff(vec4f(p, r), vec4f(seen, info), vec4f(half, 1.), vec4f(0., 0., 0., 1.));
    } else {
        atomicSub(&indirect[1], 1u);
    }
}

fn emit(f: Flake, carried: f32) {
    var flake = f;
    let d = length(f.p.xyz);
    flake.info.x *= mix(smoothstep(1., 3., d), smoothstep(.59, 1.95, d), carried);
    if flake.p.w < .00001 || flake.info.x <= .02 {
        return;
    }
    grains[atomicAdd(&indirect[6], 1u)] = flake;
}

// Speed of the snow `far` along a finger. The slowest rolls up and along with the ski. The
// fastest leans outward and falls behind, so the sheet curls over and sweeps back.
fn leave(along: vec3f, aside: vec3f, up: vec3f, turn: vec2f, far: f32) -> vec3f {
    let lean = turn.x + turn.y * (.25 - .6 * far);
    let out = length(aside) + .01;
    let high = length(up);
    let way = aside / out * max(0., out * cos(lean) - high * sin(lean)) + up / max(high, .01) * (high * cos(lean) + out * sin(lean));
    return along * (1.05 - .6 * far) + way * (.1 + far);
}

fn thrown(i: u32, copies: u32) {
    let group = i / copies;
    let seed = seeds[group];
    let sub = i % copies;
    // A replay seek can load the same throws into different ring slots.
    // Anchor the powder (including the clumps stirring it) to the throw.
    var pattern = group * 64u;
    let powder = grid.lean.z * saturate((seed.shares.z - seed.shares.y) * 20.);
    // An isolated High capture without the volume must throw the same snow.
    if grid.lean.w > 0. && seed.shares.z > seed.shares.y {
        pattern = bitcast<u32>(seed.a.w) ^ (bitcast<u32>(seed.a.x) * 7919u)
            ^ (bitcast<u32>(seed.a.z) * 104729u);
    }
    let k = pattern + sub;
    let r = random3(k);
    let load = seed.b.w;
    let role = (f32(sub) + .5) / f32(copies);
    var kind = GRAIN;
    if role < seed.shares.x {
        kind = PUFF;
    } else if role < seed.shares.y {
        kind = CLOD;
    } else if role < seed.shares.z {
        kind = DUST;
    }
    // A body breaks the snow into pieces rather than cutting it to grains.
    let impact = seed.lastB.w > .5;
    let carried = max(0., -seed.lastB.w);
    if impact && kind == GRAIN && r.z < .5 {
        kind = select(CLOD, PUFF, r.x < load);
    }
    let puffy = kind == PUFF || kind == DUST;

    // A ski throws snow in fingers: all of one leaves from one spot in one direction, some of it
    // fast and some slow, so it draws itself out as it flies. Pieces of a finger share what is
    // random about it.
    let fingers = max(1u, u32(seed.shares.x * f32(copies) / STEPS + .5));
    let finger = select(sub % fingers, min(sub / u32(STEPS), fingers - 1u), kind == PUFF);
    let g = pattern + select(finger, sub, impact);
    let one = random3(g + 61403u);
    // On a light edge keep the base of the sheet continuous. Thin the
    // individual crystals independently so they don't leave in volleys.
    let sheet = !impact && kind == PUFF;
    let chance = mix(select(sqrt(load), .75 * load, kind == GRAIN),
        min(.89, .20 + .99 * load), carried);
    if !sheet && random(k + 9472u) > chance {
        return;
    }
    let sweep = seed.a.xyz - seed.lastA.xyz;
    let travel = smoothstep(.03, .26, length(sweep));
    let slice = (f32(finger) + random(g + 83472u)) / f32(fingers);
    // Stagger the four speeds within a finger. Firing them together
    // concentrates an entire strip of the ski into one moving tuft.
    // A stationary stop keeps the fingers together at the edge.
    let offset = f32(sub % u32(STEPS)) * .38197 * travel;
    let phase = select(random(k + 83472u), fract(slice + offset), sheet);
    let t = cfg.eye.w - seed.a.w + (1. - phase) * seed.lastA.w;
    if t < 0. {
        return;
    }
    // Stratify the cut along the edge, without locking position to
    // departure time. The same samples work in switch and in a stop.
    let section = (f32(finger) + one.x) / f32(fingers);
    // Scatter grains locally about the same root without correlating their
    // lift, size or lifetime with their position along the base.
    let stray = (random(k + 73343u) - .5) * (.06 + .28 * travel);
    let along = select(saturate(section + select(stray, 0., sheet)), one.x, impact);
    var root = mix(mix(seed.lastA.xyz, seed.lastB.xyz, along), mix(seed.a.xyz, seed.b.xyz, along), phase);
    // Snow lies in lumps, and a lump flies further than what is loose around it. Without that the
    // top of the sheet would be as even as a hedge.
    let lump = .4 * noise(root.xz * .9 + 7.) + .35 * noise(root.xz * 2.3) + .25 * noise(root.xz * 7.1 + 19.);
    let edge = seed.a.xyz - seed.b.xyz;
    let axis = edge * inverseSqrt(max(dot(edge, edge), .0001));
    let alongSki = dot(seed.v.xyz, axis) * axis;
    let across = seed.v.xyz - alongSki;
    let push = length(across);
    let n = seed.normal.xyz;
    var lift = dot(across, n) * seed.throwing.y * cfg.wind.z;
    var aside = across - dot(across, n) * n;
    var ahead = 1.;
    var narrow = 1.;
    let own = random3(g + 90121u);
    if !impact {
        // Snow comes up from under the whole width of the ski. In deep snow some of it rolls over
        // the ski instead of going aside, falls behind and parts round the shins.
        let out = normalize(aside + .001 * axis);
        root += out * .16 * (own.x - .7) + n * .05 * own.y;
        if own.z < seed.normal.w {
            aside *= 1.1 * own.x - .3;
            lift *= .55 + .4 * own.y;
            ahead = 1.35;
            narrow = .25;
        }
    }
    // Slow snow hardly draws itself out. The puffs of one finger must not lie on one spot, for
    // together they look like a ball of cotton wool.
    if !impact && puffy {
        root += (r - .5) * vec3f(.16, .05, .16);
    }
    // From the slowest snow of the finger to the fastest.
    var far = (f32(sub % u32(STEPS)) + .5) / STEPS;
    if kind != PUFF {
        far = mix(.1, 1.18, sqrt(r.x));
    }
    let vigour = mix(.55, 1.35, lump);
    let turn = vec2f(seed.throwing.x * (one.y - .5), 1.) * narrow;
    let on = alongSki * (.85 + .4 * one.z) * ahead;
    let jitter = (r - .5) * 2.;
    var v = leave(on, aside, n * lift, turn, far) * vigour;
    v += jitter * (push * seed.throwing.z * select(.6, .25, puffy) + .06 + seed.more.z);
    if impact {
        // A body bursts the snow outward all round.
        v = seed.v.xyz * (.6 + .9 * r.x) + jitter * (push * .6 + .1 + seed.more.z);
        v.y += .3 * push * r.y;
    }

    if carried > 0. {
        // The same throw breaks at several speeds. The leading curl
        // stays near the turned-up ski, with finer flecks clearing it
        // and dropping back through the sheet under drag.
        let speed = length(alongSki);
        // Adjacent handfuls crest together when a ski cuts a deeper
        // pocket. Keep that variation anchored to the slope.
        let pocket = .52 * noise(root.xz * .27 + 33.) + .48 * lump;
        let crest = smoothstep(.37, .76, pocket) * smoothstep(.14, .53, load);
        let run = .24 + .08 * crest;
        // A running ski rolls a shallow bow over its tip. Only the
        // sideways impulse of a loaded edge can send up a high fan.
        let cut = smoothstep(.7, 4.4, length(aside));
        let roll = min(2.25, .067 * speed + .84 * load);
        let rise = min(5.8, roll + cut * (.14 * speed + .38 * push)) * (.84 + .41 * crest);
        let turnUp = n * rise * (.53 + .70 * one.z);
        let travelV = alongSki * (.91 + .20 * crest + run * far + .18 * (one.y - .5));
        let spread = aside * (.62 + .76 * one.z) + turnUp * (.65 + .47 * far);
        let release = travelV + spread + jitter * (.34 + .25 * load);
        v = mix(v, release, carried);
    }

    // Exact path under gravity with linear drag.
    var tau = seed.sizes.w;
    var life = seed.more.y * (.65 + .7 * r.z);
    if kind == PUFF {
        life = seed.sizes.x * (.75 + .5 * one.x);
    } else if kind == CLOD {
        tau = max(tau * 2.2, .8);
        life = 1.5;
    } else if kind == GRAIN {
        tau *= 1.2;
    }
    tau *= 1. + .25 * carried;
    var fall = 9.81 * tau;
    // The finest snow stops first, then hangs for a moment and drifts off.
    let fine = kind == DUST || (kind == GRAIN && r.z > .96 && seed.shares.z > seed.shares.y);
    if fine {
        tau = .16;
        life = seed.sizes.x * (2. + r.z);
        fall = .1 + .15 * r.y;
    }
    if t >= life {
        return;
    }
    let terminal = select(.25, .4, fine) * atLaunch(root.xz, t) - vec3f(0., fall, 0.);
    let decay = exp(-t / tau);
    let drag = tau * (1. - decay);
    let age = t / life;
    var p = root - cfg.eye.xyz + v * drag + terminal * (t - drag);
    // Analytic curl-wake turbulence: powder plumes billow and swirl into eddies
    // behind the moving skier instead of expanding on sterile parabolas.
    if puffy {
        let rideSpeed = length(cfg.ride.xyz);
        let wake = smoothstep(.04, .45, t) * (1. - .35 * smoothstep(.5, 1., age));
        let wp = root.xz * .75 + vec2f(t * 1.4, -t * 1.1) + one.xy * 6.;
        let n1 = noise(wp) - .5;
        let n2 = noise(wp * 1.9 + 13.7) - .5;
        let n3 = noise(wp.yx * 1.4 + 29.3) - .5;
        let swirl = (.14 + .018 * min(rideSpeed, 25.)) * wake * (t + .25 * t * t);
        p += vec3f(n1 * 1.2 + n3 * .5, abs(n2) * .65 - .12 * n3, n3 * 1.2 - n1 * .5) * swirl;
    }
    let velocity = mix(terminal, v, decay);
    let wet = min(seed.more.x, .98);
    if kind == DUST {
        let radius = seed.shares.w * (1.1 + 3.2 * sqrt(age)) * (.7 + .6 * r.y);
        let shown = smoothstep(.04, .3, age) * (1. - age) * (1. - smoothstep(.35, .9, age))
            * smoothstep(1.5, 4., length(p));
        soft(p, radius, HAZE * load * seed.v.w * shown, vec3f(r.x, age, wet), velocity * .04, 0.,
            powder * .75 * (1. - smoothstep(.56, .94, t)), velocity, 0.);
        return;
    }
    if puffy {
        // It leaves the ski packed and white. The same snow over more room covers less.
        let first = mix(.28, .16, carried) * seed.shares.w;
        let spread = select(1., 1. + travel * mix(.45, .06, smoothstep(0., .45, age)), sheet);
        let radius = first * (1. + 3.6 * sqrt(age)) * (.75 + .5 * r.y) * spread;
        let reach = .72 / STEPS;
        var half = .5 * drag * vigour * (leave(on, aside, n * lift, turn, far + reach)
            - leave(on, aside, n * lift, turn, far - reach));
        if impact {
            half = velocity * .02;
        } else {
            // Cover the intervening section of edge as the snow peels
            // away. A glancing cut stretches back into a thin streamer.
            // A bow breaks into a low fan over the shovel. As pieces
            // fall behind they lose the long streak of a fast edge.
            half = mix(half, .023 * drag * (v - alongSki), carried);
            half += (velocity - cfg.ride.xyz) * .003 - .22 * sweep / f32(fingers);
        }
        // Packed where it leaves the ski, and two hands further it is a veil.
        // A moving bow is still packed until it clears the ski. Its
        // travel relative to the shovel controls when it thins out.
        let gone = length(v - alongSki * carried) * drag;
        // The veil of a hard cut is thicker, and a body breaks out more in one piece.
        let veil = select(VEIL * mix(.7, 1.6, load), .16, impact);
        let packed = veil + (1. - veil) * exp(-gone / select(PACKED, .5, impact) - 3. * t);
        let clumping = smoothstep(.2, .75, lump);
        let fill = select(clumping, .18 + .72 * clumping, sheet);
        let depth = min(seed.more.w * seed.v.w * load * mix(1.4, .6, far) * 2. * fill, .15 + .5 * load) * packed
            * smoothstep(0., .02, t) * (1. - age * age);
        let area = select(1., chance / (spread * spread * (1. + .35 * travel)), sheet);
        // A hard stop piles snow into a coherent fan. A fast moving
        // edge stretches and breaks the sheet into airborne fines.
        let fines = mix(.24, .74, max(travel, carried));
        // Stagger the thinning of the four speeds from one root, so
        // they don't vanish together when seen from close up.
        let stagger = select(0., f32(sub % u32(STEPS)) / STEPS, sheet);
        soft(p, radius, depth * mix(area, 1., carried), vec3f(one.y, age, wet), half, carried,
            powder * fines * smoothstep(.075, .22, t), velocity, stagger);
        return;
    }
    // Grains thin out by number, not by turning to grey glass.
    if random(k + 2221u) < smoothstep(.45, 1., age) {
        return;
    }
    var radius = seed.sizes.z * (.55 + 1.25 * r.y * r.y);
    if kind == CLOD {
        radius = seed.sizes.y * (.4 + 1.5 * r.y * r.y * r.y);
        if powder > 0. && t < .8 {
            // The heavy clod drags air along its path without becoming dust.
            // Trail the impulse a little behind it as it decelerates.
            let pull = powder * load * radius * 145. * (1. - smoothstep(.3, .8, t));
            entrain(inGrid(p - velocity * min(.025, .5 * t)), velocity, 0., pull);
        }
    }
    // Let a few chips pass in front, but don't seed a white spray across
    // the back and shoulders. The ribbon at the feet stays fully visible.
    let space = open(p);
    let covers = mix(select(.035, .10, kind == CLOD || cfg.head.w > .3), 1., space);
    // Fine powder reads as a brief veil near the goggles. Keep
    // spilled lumps at their original size even on a heavy turn.
    let near = 1. - smoothstep(2.1, 4.5, length(p));
    radius *= 1. + carried * select(0., .48 + .30 * r.x + .21 * near, kind == GRAIN);
    // A few grains hang in the wind. Their contrast falls as the
    // cloud disperses, especially when they cross a close chase lens.
    // Keep a face shot sharp while standing among the tips.
    let chase = smoothstep(1.5, 3.2, length(cfg.hip.xyz));
    let inFocus = mix(1., smoothstep(1.15, 3.8, length(p)), chase);
    let diffuse = select(.42, .86, fine) * smoothstep(.12, .68, t);
    let cover = covers * (1. - .25 * carried * (1. - near)) * inFocus * (1. - diffuse);
    let glint = seed.throwing.w * select(1., .62, fine) * (1. - .71 * carried);
    emit(Flake(vec4f(p, radius), vec4f(cover, kind + wet * .5, r.x, t),
        vec4f(velocity - .5 * cfg.ride.xyz * f32(kind == GRAIN), glint)), carried);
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
    let wind = cfg.windDir.xy;
    // Two depth layers: near sharp flakes (12 m) and mid soft flakes (30 m).
    let rate = vec2f(.5, .42) + .44 * r.zx;
    let phase = time * rate + r.yx * vec2f(20., 17.);
    let swirl = vec2f(cos(phase.x), sin(phase.y)) * .65;
    let drift = vec2f(-sin(phase.x), cos(phase.y)) * rate * .65;
    let share = vec2f(.7 + .4 * sin(r.x + 1.), .7 + .4 * cos(r.z + 1.));
    // Large ones sink slowly.
    let fall = (-1.65 - r.y * 0.9) * (1.3 - .3 * cfg.wind.x);
    // How far it came, not how fast it goes times the time: every gust would move
    // all of the snow by the whole run.
    let gone = vec3f(cfg.windDir.zw * share + swirl, fall * time).xzy;
    let flow = vec3f(wind * share + drift, fall).xzy - cfg.ride.xyz;
    // Use the flake's own index. An odd number of spray grains ahead
    // of it in this dispatch must not swap the near and distant snow.
    let nearLayer = (k & 1u) == 0u;
    let box = select(30., 12., nearLayer);
    let p = (fract(r + (gone - cfg.eye.xyz) / box) - .5) * box;
    let radius = select(.007 + .008 * r.y, .004 + .005 * r.y, nearLayer) * cfg.wind.x;
    // Fade on both faces of the moving volume before wrapping. Even a
    // side-on flake can cross the field of view when the camera turns.
    let edge = max(max(abs(p.x), abs(p.y)), abs(p.z)) / box;
    // A crystal practically touching the lens is out of focus.
    let cover = select(.68, .91, nearLayer) * (1. - smoothstep(.42, .5, edge))
        * smoothstep(.14, .48, length(p));
    emit(Flake(vec4f(p, radius), vec4f(cover, SNOWFALL, r.x, 0.), vec4f(flow, 0.)), 0.);
}

// The puffs are drawn far to near. Thin slices of the depth, thinner near the
// camera, order them well enough: two in one slice look alike.
fn slice(p: vec3f) -> u32 {
    let deep = clamp(log2(max(dot(p, cfg.ahead.xyz), .5) * 2.) / 7., 0., 1.);
    return BINS - 1u - u32(deep * f32(BINS - 1u));
}

fn count() -> u32 {
    return min(atomicLoad(&indirect[1]), arrayLength(&puffs));
}

@compute @workgroup_size(64) fn shade(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= count() {
        return;
    }
    let p = puffs[id.x].p.xyz;
    let side = grid.corner.w;
    // What lies behind snow that nothing shows through need not be drawn.
    let far = length(p);
    var front = 0.;
    for (var k = 0; k < 14 && front < BURIED; k++) {
        let q = p * (1. - (puffs[id.x].p.w + side * (1. + 1.6 * f32(k))) / far);
        if dot(p, q) <= 0. {
            break;
        }
        front += thick(q) * side * 1.6 * clear(q) * few(q, .25);
    }
    if front >= BURIED {
        puffs[id.x].light.w = -1.;
        atomicAdd(&bins[slice(p)], 1u);
        return;
    }
    // Out through the spray to the sun, in steps that grow.
    var through = 0.;
    var at = side * .9;
    for (var k = 0; k < 9; k++) {
        let step = side * (.7 + .16 * f32(k));
        through += thick(p + cfg.sun.xyz * at) * step;
        at += step;
    }
    var above = 0.;
    for (var k = 1; k < 5; k++) {
        above += thick(p + vec3f(0., side * 1.3 * f32(k), 0.)) * side * 1.3;
    }
    let d = side * 1.1;
    let slope = vec3f(thick(p + vec3f(d, 0., 0.)) - thick(p - vec3f(d, 0., 0.)),
        thick(p + vec3f(0., d, 0.)) - thick(p - vec3f(0., d, 0.)),
        thick(p + vec3f(0., 0., d)) - thick(p - vec3f(0., 0., d)));
    let steep = length(slope);
    let out = -slope / max(steep, .0001) * steep / (steep + .35 * thick(p) + .2);
    // Snow is white: light that is scattered once is scattered on, not lost, so
    // deep inside it is dimmer but never dark.
    let sun = max(exp(-.35 * through), .84 * exp(-.04 * through));
    puffs[id.x].v.w = max(exp(-.4 * above), .55 * exp(-.05 * above));
    puffs[id.x].light = vec4f(out, sun);
    atomicAdd(&bins[slice(p)], 1u);
}

@compute @workgroup_size(1) fn sum() {
    var before = 0u;
    for (var k = 0u; k < BINS; k++) {
        let here = atomicLoad(&bins[k]);
        atomicStore(&bins[k], before);
        before += here;
    }
}

@compute @workgroup_size(64) fn sort(@builtin(global_invocation_id) id: vec3u) {
    if id.x < count() {
        order[atomicAdd(&bins[slice(puffs[id.x].p.xyz)], 1u)] = id.x;
    }
}

// Two puffs blended in either order can differ by a code value in the PNG.
// Compare the snow itself, since its slot depends on GPU scheduling.
fn nearer(i: u32, j: u32) -> bool {
    let a = puffs[i].p;
    let b = puffs[j].p;
    let da = dot(a.xyz, cfg.ahead.xyz);
    let db = dot(b.xyz, cfg.ahead.xyz);
    if da != db {return da < db;}
    let left = array(a, puffs[i].info, puffs[i].v);
    let right = array(b, puffs[j].info, puffs[j].v);
    for (var k = 0u; k < 3u; k++) {
        for (var c = 0u; c < 4u; c++) {
            if left[k][c] != right[k][c] {return left[k][c] < right[k][c];}
        }
    }
    return false;
}

// After scatter the counters point just past each slice. One invocation
// per disjoint slice. Only still exports need this exact back-to-front pass.
@compute @workgroup_size(1) fn orderStill(@builtin(global_invocation_id) id: vec3u) {
    var first = 0u;
    if id.x > 0u {first = atomicLoad(&bins[id.x - 1u]);}
    let end = atomicLoad(&bins[id.x]);
    for (var gap = (end - first) / 2u; gap > 0u; gap /= 2u) {
        for (var i = first + gap; i < end; i++) {
            let item = order[i];
            var j = i;
            while j >= first + gap && nearer(order[j - gap], item) {
                order[j] = order[j - gap];
                j -= gap;
            }
            order[j] = item;
        }
    }
}
