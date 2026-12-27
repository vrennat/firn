// Draws thrown snow: a soft body of many small puffs with a sunny and a shaded
// side, drawn far to near, and in and around it solid grains and a few clods.
struct Puff {
    p: vec4f,
    info: vec4f,
    v: vec4f,
    light: vec4f,
}

struct Flake {
    p: vec4f,
    info: vec4f,
    v: vec4f,
}

struct Grid {
    corner: vec4f,
    lean: vec4f,
    cells: array<u32>,
}

const CLOD = 2.;
const SNOWFALL = 5.;
// Width of the crumb texture on the snow, m.
const TILE = .62;

@group(0) @binding(1) var terrain: texture_2d_array<f32>;
// What skiers dug and piled up, in 5 cm and 20 cm cells. See trails.rs.
@group(0) @binding(3) var pressed: texture_2d<f32>;
@group(0) @binding(8) var pressed_far: texture_2d<f32>;
// The layouts of spawn.wgsl.
@group(2) @binding(0) var<storage, read> puffs: array<Puff>;
@group(2) @binding(1) var<storage, read> flakes: array<Flake>;
@group(2) @binding(2) var<storage, read> order: array<u32>;
@group(2) @binding(3) var<storage, read> grid: Grid;
@group(2) @binding(4) var crumbs: texture_2d<f32>;
@group(2) @binding(5) var wrap: sampler;
@group(3) @binding(0) var zbuf: texture_depth_multisampled_2d;

const QUAD = array<vec2f, 4>(vec2f(-1, -1), vec2f(1, -1), vec2f(-1, 1), vec2f(1, 1));

// Height change by skiers at a point of the hill, as fine as ring `l` shows it.
fn dug(p: vec2f, l: i32) -> f32 {
    if l < 2 {
        let side = .05 * f32(textureDimensions(pressed).x);
        return textureSampleLevel(pressed, bilinear, p / side, 0.).x;
    }
    if l > 3 {return 0.;}
    let side = .2 * f32(textureDimensions(pressed_far).x);
    return textureSampleLevel(pressed_far, bilinear, p / side, 0.).x;
}

// Snow surface under a point near the camera, relative to the eye.
fn ground(p: vec2f) -> f32 {
    let far = max(abs(p.x), abs(p.y));
    var l = 0;
    while l < 9 && far > 56. * frame.levels[l].z {
        l++;
    }
    let level = frame.levels[l];
    let cell = vec2i(round((frame.eye.xz + p - .025) / level.z)) & vec2i(127);
    return textureLoad(terrain, cell, l, 0).x + dug(frame.eye.xz + p, l) + level.w;
}

// Whether the sun clears the slope and the trench walls next to a point. The
// shadow map only knows the side of the ground that faces the sun.
fn clearOfSlope(p: vec3f) -> f32 {
    let sun = frame.sun.xyz;
    let level = max(length(sun.xz), .001);
    var light = 1.;
    for (var k = 0; k < 2; k++) {
        let reach = select(.35, 1.6, k == 1);
        let over = p.y + reach * sun.y / level - ground(p.xz + sun.xz * reach / level);
        light *= smoothstep(-.05, .05, over);
    }
    return light;
}

// Sun past trees, rocks, slopes and clouds. Uses mid (64 m) and far (240 m) cascades
// so spray plumes stay shadowed cleanly without self-shadowing in cascade 0.
fn openSun(p: vec3f) -> f32 {
    let veil = veiled();
    if veil == 1. {
        return 1.;
    }
    let open = clearOfSlope(p) * terrainLight(p);
    let step = 1.2 / vec2f(textureDimensions(shadows));
    for (var c = 1; c < 3; c++) {
        let q = frame.lights[c] * vec4f(p, 1.);
        if max(abs(q.x), abs(q.y)) > .98 || q.z <= 0. || q.z >= 1. {
            continue;
        }
        let uv = q.xy * vec2f(.5, -.5) + .5;
        let bias = select(.0009, .0014, c == 2);
        var light = 0.;
        for (var k = 0; k < 4; k++) {
            let at = uv + step * vec2f(f32(k & 1) - .5, f32(k>>1) - .5) * 1.6;
            light += .25 * textureSampleCompareLevel(shadows, comparison, at, c, q.z + bias);
        }
        return mix(open * light, 1., veil);
    }
    return mix(open, 1., veil);
}

fn hidden() -> vec4f {
    return vec4f(-3., -3., 0., 1.);
}

// How thick the spray is at a point, as optical depth for each metre.
fn thick(p: vec3f) -> f32 {
    var q = p - grid.corner.xyz;
    q.y -= dot(grid.lean.xy, q.xz);
    let at = vec3i(floor(q / grid.corner.w));
    let side = vec3i(64, 32, 64);
    if any(at < vec3i(0)) || any(at >= side) {
        return 0.;
    }
    return f32(grid.cells[at.x + side.x * (at.y + side.y * at.z)]) / 256.;
}

struct Soft {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) tile: vec2f,
    @location(2) p: vec3f,
    // Height above the snow.
    @location(3) over: f32,
    @location(4) @interpolate(flat) right: vec3f,
    @location(5) @interpolate(flat) up: vec3f,
    // Optical depth, random number, age, wetness.
    @location(6) @interpolate(flat) how: vec4f,
    @location(7) @interpolate(flat) light: vec4f,
    @location(8) @interpolate(flat) sky: f32,
    // Place in the texture for the finest grain, which nothing stretches.
    @location(9) grain: vec2f,
    // Puff world radius for soft-particle intersection fading.
    @location(10) @interpolate(flat) radius: f32,
}

fn body(i: u32, f: Puff, right: vec3f, up: vec3f) -> Soft {
    let r = f.p.w;
    var p = f.p.xyz;
    // A puff that comes down spreads on the snow and is gone with it.
    let under = ground(p.xz) + .25 * r - p.y;
    p.y += max(under, 0.);
    var out: Soft;
    out.pos = hidden();
    out.how = f.info;
    out.how.x *= 1. - smoothstep(0., .35, under);
    if out.how.x < .01 {
        return out;
    }
    // Drawn out along its finger, and a round patch where that points at the eye.
    let flow = vec2f(dot(f.v.xyz, right), dot(f.v.xyz, up));
    let reach = length(flow);
    let turn = f.info.y * 6.283;
    let dir = normalize(mix(vec2f(cos(turn), sin(turn)), flow / max(reach, .0001), smoothstep(.1, .5, reach / r)));
    let long = 1. + reach / r;
    let axis = dir.x * right + dir.y * up;
    let side = dir.x * up - dir.y * right;
    let q = QUAD[i];
    let corner = p + (q.x * long * axis + q.y * side) * r;
    out.pos = onScreen(corner);
    out.uv = q;
    // Fine threads along the finger, as long as it is and of one width on every puff.
    out.tile = q * vec2f(.3 * long, 1.) * r / TILE + vec2f(f.info.y * 17.3, f.info.y * 41.7 + f.info.x * 9.1);
    // Finer near the camera, where it would turn into flakes.
    let near = clamp(length(p) / 3.6, .3, 1.);
    out.grain = q * vec2f(.55 * long, 1.) * r / (.55 * TILE * near) + vec2f(f.info.y * 31.7, f.info.y * 11.3 + f.info.x * 5.3);
    out.p = corner;
    out.over = corner.y - ground(corner.xz);
    out.right = axis;
    out.up = side;
    out.light = f.light;
    out.sky = f.v.w;
    out.radius = r;
    return out;
}

fn nothing() -> Soft {
    var out: Soft;
    out.pos = hidden();
    return out;
}

@vertex fn puff(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> Soft {
    let f = puffs[order[instance]];
    if f.light.w < 0. {
        return nothing();
    }
    var out = body(i, f, normalize(frame.inverse[0].xyz), normalize(frame.inverse[1].xyz));
    if out.how.x >= .01 {
        out.light.w *= openSun(f.p.xyz);
    }
    return out;
}

// The same puffs seen from the sun.
@vertex fn puff_shadow(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> Soft {
    // Sample half the puffs. Doubling the optical depth made even the
    // last thin wisps leave scattered, fully opaque shadow texels.
    var f = puffs[instance];
    if fract(f.info.y * 37.3) < .5 {
        return nothing();
    }
    // Not cut off where the near map ends.
    let q = frame.lights[0] * vec4f(f.p.xyz, 1.);
    // The ski trail already shades the snow that has settled onto it.
    let loft = smoothstep(0., .5, f.p.y - ground(f.p.xz));
    f.info.x *= (1. - smoothstep(.7, .97, max(abs(q.x), abs(q.y)))) * loft;
    let x = normalize(cross(frame.sun.xyz, vec3f(0., 1., 0.)));
    return body(i, f, x, cross(x, frame.sun.xyz));
}

// Optical depth of a puff at a point of it. `thread` is how much snow flies along this line of
// the finger. There is no outline: it only gets thinner, sooner between the threads.
fn depth(t: Soft, thread: f32) -> f32 {
    let inside = max(0., 1. - dot(t.uv, t.uv));
    let touch = smoothstep(-.03, .09, t.over);
    return t.how.x * 3.3 * inside * inside * mix(1., .42 + 1.35 * thread, .45 + .22 * t.how.y) * touch;
}

@fragment fn mask(t: Soft) {
    let thread = textureSample(crumbs, wrap, t.tile).x;
    // Snow in the air lets part of the light through, a thin veil nearly all.
    if smoothstep(.28, .9, 1. - exp(-.9 * depth(t, thread))) < .02 + .98 * hash(floor(t.pos.xy) + t.how.y * 97.) {
        discard;
    }
}

// A chip of packed snow: five straight cuts, no two chips alike. Returns how far
// inside the outline a point is, and the direction of the nearest cut.
fn chip(q: vec2f, random: f32) -> vec3f {
    var most = vec3f(-1., 0., 0.);
    for (var k = 0; k < 5; k++) {
        let r = fract(random * vec2f(37.1, 91.7) + f32(k) * vec2f(.618, .381));
        let turn = (f32(k) + .7 * r.x) * 1.2566;
        let dir = vec2f(cos(turn), sin(turn));
        let out = dot(q, dir) / (.52 + .4 * r.y);
        if out > most.x {
            most = vec3f(out, dir);
        }
    }
    return vec3f(1. - most.x, most.yz);
}

// Thrown snow is lit like the slope it came from: by the same sky in the shade, where it all but
// melts into the slope, and by the sun where that shines on it. `thin` is 1 for a veil that light
// gets through and 0 for packed snow, `least` the sunlight on the side that faces away.
fn snowLight(n: vec3f, lit: f32, wet: f32, thin: f32, least: f32) -> vec3f {
    let slope = normalize(vec3f(-grid.lean.x, 1., -grid.lean.y));
    let m = normalize(slope + .6 * n);
    // In the shade the snow already gets the blue light of the sky. Only
    // brighten sunlit grains and the translucent edges of a plume.
    let sky = frame.ambient.rgb * skyOn(m) * (1. + .13 * lit + .25 * thin)
        + vec3f(.072, .071, .063) * (1. - lit) * (.58 + .42 * m.y) * sunshine();
    // On its way through, warm light turns white.
    let white = mix(frame.direct.rgb, vec3f(dot(frame.direct.rgb, vec3f(.3, .5, .2))), .45);
    let key = white * lit * mix(least, 1., smoothstep(-.4, .8, dot(n, frame.sun.xyz)));
    return (sky + key) * (vec3f(.89, .972, 1.) - wet * vec3f(.19, .18, .14));
}

// Sunlight on the side of thrown snow that faces away from the sun, more when one looks toward it.
fn behind(p: vec3f) -> f32 {
    return mix(.5, .95, smoothstep(-.6, .5, dot(normalize(p), frame.sun.xyz)));
}

// Fine snow sends most of the light on the way it came, so against the sun a veil lights up.
fn through(p: vec3f, lit: f32) -> vec3f {
    let ahead = saturate(dot(normalize(p), frame.sun.xyz));
    return frame.direct.rgb * lit * (.12 * ahead + .75 * pow(ahead, 6.));
}

@fragment fn puff_paint(t: Soft) -> @location(0) vec4f {
    let tex = textureSample(crumbs, wrap, t.tile);
    // Keep soft cohesive snow texture even in thin veils without harsh static speckling.
    let fine = smoothstep(.15, .85, textureSample(crumbs, wrap, t.grain).y);
    var share = 1. - exp(-depth(t, tex.x) * (.72 + .45 * fine));
    if share < .004 {
        discard;
    }
    // Soft-particle depth fade across all 4 MSAA depth samples: crisp edges
    // around poles/skis and smooth blending into rocks, trees, rails and pipe walls.
    let hi = vec2i(textureDimensions(zbuf)) - 1;
    let tc = clamp(vec2i(t.pos.xy), vec2i(0), hi);
    let fragD = .06 / max(t.pos.z, 1e-5);
    let fadeRange = max(.09, t.radius * .45);
    var vis = 0.;
    for (var s = 0; s < 4; s++) {
        let sz = textureLoad(zbuf, tc, s);
        let sceneD = .06 / max(sz, 1e-5);
        vis += smoothstep(0., fadeRange, sceneD - fragD) * .25;
    }
    share *= vis;
    if share < .004 {
        discard;
    }
    let toward = normalize(cross(t.right, t.up));
    let facing = select(-toward, toward, dot(toward, t.p) < 0.);
    let own = t.up * (t.uv.y * .6 + (tex.w - .5) * .7) + facing * .5;
    let n = normalize(own * .35 + t.light.xyz * 1.25 + vec3f(0., .15, 0.));
    // The last sun of the day shines through the length of it. Dark against a bright slope it
    // would be smoke.
    let low = 1. - smoothstep(.13, .24, frame.sun.y);
    let sun = mix(t.light.w, sqrt(t.light.w), .7 * low);
    let thin = 1. - share;
    // Most of the light goes on nearly the way it came, so the side away from the sun is bright.
    let back = behind(t.p);
    let color = snowLight(n, sun, t.how.w, thin, back + .2 * low) * mix(.76, 1., t.sky)
        + through(t.p, sun) * (.3 + .7 * thin) * (1. - .5 * t.how.w)
        + warmLamps(t.p,n,.12)*(.56+.26*thin);
    return vec4f(air(t.p, color) * share, share);
}

struct Paint {
    @location(0) color: vec4f,
    @builtin(sample_mask) samples: u32,
}

// Covers a share of the four samples. Turning the pattern with the piece lets
// thin layers add up instead of hiding behind each other.
fn covered(share: f32, turn: f32) -> u32 {
    let bits = array<u32, 5>(0u, 1u, 9u, 11u, 15u)[u32(clamp(share, 0., 1.) * 4. + .5)];
    let by = u32(turn * 3.99);
    return ((bits << by) | (bits >> (4u - by))) & 15u;
}

struct Speck {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) color: vec3f,
    // Coverage, random number, 1 for a clod.
    @location(2) @interpolate(flat) how: vec3f,
}

@vertex fn grain(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> Speck {
    let f = flakes[instance];
    let kind = floor(f.info.y);
    let clod = kind == CLOD;
    let wet = fract(f.info.y) * 2.;
    var p = f.p.xyz;
    var r = f.p.w;
    var cover = f.info.x;
    var v = f.v.xyz;
    let random = f.info.z;
    if kind < SNOWFALL {
        let rest = ground(p.xz) + max(.004, .4 * r);
        let under = rest - p.y;
        if under > 0. {
            p.y = rest;
            v = vec3f(0.);
            cover *= 1. - smoothstep(.02, .30, under);
            r *= 1. - select(0., smoothstep(.05, .45, under), clod);
        }
    }
    if cover < .03 {
        return Speck(hidden(), vec2f(0.), vec3f(0.), vec3f(0.));
    }
    let right = normalize(frame.inverse[0].xyz);
    let up = normalize(frame.inverse[1].xyz);
    let clip = straight(p);
    // Grains thinner than a pixel keep a pixel's width and cover less of it.
    let pixel = max(0., clip.w) * length(frame.inverse[1].xyz) * frame.viewport.w;
    let least = pixel * .95;
    if r < least {
        cover *= clamp(r / least, .28, 1.);
        r = least;
    }
    let flow = vec2f(dot(v, right), dot(v, up));
    let speed = length(flow);
    var dir = flow / max(speed, .001);
    if clod || speed < .2 {
        let turn = random * 6.283 + select(0., frame.eye.w * (14. * random - 7.), speed >= .2);
        dir = vec2f(cos(turn), sin(turn));
    }
    // A short exposure draws each grain out along its path.
    let trail = select(min(speed * .0035, .045), min(speed * .0021, .05), kind == SNOWFALL) * f32(!clod);
    let q = QUAD[i];
    let corner = p + (dir.x * right + dir.y * up) * q.x * (r + trail) + (dir.x * up - dir.y * right) * q.y * r;
    // The body of the spray shades the grains in and behind it.
    let sun = frame.sun.xyz;
    let over = .25 * (thick(p + sun * .15) + thick(p + sun * .4)) + .4 * thick(p + sun * .8);
    let lit = openSun(p) * max(exp(-.35 * over), .8 * exp(-.04 * over));
    // Each grain shows the sun one of its faces.
    let face = normalize(vec3f(random - .5, .1 + .7 * fract(random * 7.13), fract(random * 31.7) - .5));
    var color = snowLight(face, lit, wet, .5, behind(p)) + through(p, lit) + warmLamps(p,face,.22);
    // Now and then a face flashes.
    let spin = fract(random * 53.7 + frame.eye.w * (2.5 + 5. * fract(random * 13.3)));
    let flash = smoothstep(.93, 1., spin) * min(1., 3. * pixel / r);
    color += vec3f(1., .96, .84) * lit * f.v.w * 5. * flash * frame.direct.w / 16.;
    return Speck(onScreen(corner), q, air(p, color), vec3f(cover, random, f32(clod)));
}

@fragment fn grain_paint(t: Speck) -> Paint {
    var inside = 1. - smoothstep(.55, 1.05, dot(t.uv, t.uv));
    var color = t.color;
    if t.how.z > .5 {
        let cut = chip(t.uv, t.how.y);
        inside = saturate(cut.x / max(fwidth(cut.x), .02) + .5);
        color *= .86 + .18 * dot(cut.yz, vec2f(.4, .9)) * step(cut.x, .5);
    }
    // Gentle dither keeps faint grains smooth without noisy stipple halos.
    let share = t.how.x + (hash(floor(t.pos.xy) + t.how.y * 311.) - .5) * .10;
    let samples = covered(share * inside, t.how.y);
    if samples == 0u {
        discard;
    }
    return Paint(vec4f(color, 0.), samples);
}

// Each source feeds a short train of overlapping wisps. A train travels
// through the gust field. Its phase never depends on the instantaneous gust.
@group(2) @binding(6) var<storage,read> sources: array<vec4f>;

struct Drift {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) tile: vec2f,
    @location(2) tint: vec4f,
    @location(3) @interpolate(flat) fade: f32,
}

// Clip rings are centred ahead of the eye, so check each ring's own bounds
// before reading it. Continue along the local tangent across coarse rings.
fn driftBed(p: vec2f) -> vec3f {
    let world = frame.eye.xz + p;
    var l = 0;
    while l < 9 {
        let level = frame.levels[l];
        if level.z > 0. && all(abs((world - .025) / level.z - level.xy) < vec2f(54.)) {
            break;
        }
        l++;
    }
    return slopeSample(p, l);
}

fn slopeSample(p: vec2f, l: i32) -> vec3f {
    let level = frame.levels[l];
    let texel = (frame.eye.xz + p - .025) / level.z;
    let cell = round(texel);
    let base = textureLoad(terrain, vec2i(cell) & vec2i(127), l, 0);
    return vec3f(base.x + level.w + dot(base.yz, (texel-cell)*level.z),base.yz);
}

// Meandering world-space saltation lanes aligned with the wind, 0 in the bare
// gaps between snakes and up to 1 along active sastrugi fetch channels.
fn driftLane(world_xz: vec2f, along: vec2f) -> f32 {
    let across = vec2f(-along.y, along.x);
    let u = dot(world_xz, along);
    let v = dot(world_xz, across) + 3.8 * sin(u * .038 + 1.4 * sin(dot(world_xz, across) * .047));
    let broad = field(vec2f(v * .088, u * .016) + 17.3);
    let narrow = field(vec2f(v * .24 + broad.y * 1.5, u * .043) + 41.7);
    let mix_lane = .55 * broad.x + .45 * narrow.x;
    return smoothstep(.41, .60, mix_lane);
}

// Smooth partition-of-unity horizontal distance weight across the three
// world-locked scales: near crisp snakes (tier 0) grow out of mid slope ribbons
// (tier 1), which grow out of far ridge/slope sheets (tier 2) with no ring edge.
fn driftScaleWeight(dist: f32, tier: f32) -> f32 {
    let medium = frame.effects.w > .5;
    let t01 = select(vec2f(18., 31.), vec2f(15., 26.), medium);
    let t12 = select(vec2f(62., 92.), vec2f(52., 78.), medium);
    let farEnd = select(vec2f(155., 235.), vec2f(120., 185.), medium);
    if tier < .5 {
        return smoothstep(1.6, 4.4, dist) * (1. - smoothstep(t01.x, t01.y, dist));
    }
    if tier < 1.5 {
        return smoothstep(t01.x, t01.y, dist) * (1. - smoothstep(t12.x, t12.y, dist));
    }
    return smoothstep(t12.x, t12.y, dist) * (1. - smoothstep(farEnd.x, farEnd.y, dist));
}

// Two staggered four-link ribbons per source. Near sources draw thin low snakes
// skimming the snow; mid and far sources carry the same gust fronts out across
// distant slopes and ridges so nothing pops in around the player.
@vertex fn drift(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32) -> Drift {
    let slot = 1u + 3u * (id / 8u);
    let source = sources[slot];
    let site = sources[slot + 1u];
    let rock = sources[slot + 2u];
    let hip = sources[0];
    let tier = rock.w;
    let mean = frame.look.yz;
    let speed = length(mean);
    let along = mean / max(.01, speed);
    let across = vec2f(-along.y, along.x);
    let strand = f32((id / 4u) % 2u);
    let seed = fract(site.y + strand * .618034);
    let crest = max(0., site.x);
    let hollow = max(0., -site.x);

    let lifeScale = select(select(1., 1.6, tier > .5), 2.35, tier > 1.5);
    let life = (1.15 + .55 * seed) * lifeScale;
    let age = fract(frame.eye.w / life + site.y * 17.3 - .5 * strand);
    let pace = speed * (.72 + .52 * seed);
    let reach = life * min(select(select(18., 22., tier > .5), 25., tier > 1.5), pace);

    let middle = source.xy + along * age * reach;
    let midHoriz = length(middle);
    let maxHoriz = select(select(42., 114., tier > .5), 258., tier > 1.5);
    let clip = straight(vec3f(middle.x, site.z, middle.y));
    if site.w >= .75 || clip.w < -28. || midHoriz > maxHoriz {
        return Drift(hidden(), vec2f(0.), vec2f(0.), vec4f(0.), 1.);
    }

    // Whole-strand checks only: rejecting individual corners of a quad would
    // stretch triangles across clip space.
    let onset = max(min(source.z, 10.4), speed * .90);
    let midGust = max(gust(middle), gust(source.xy));
    let midBoost = 1. + .30 * crest + select(0., .24, rock.z > 0.) - .22 * hollow;
    let spanMax = select(select(6.5, 17., tier > .5), 32., tier > 1.5);
    let scaleNear = driftScaleWeight(max(1.7, midHoriz - spanMax), tier);
    let scaleFar = driftScaleWeight(midHoriz + spanMax, tier);
    let scaleMid = driftScaleWeight(midHoriz, tier);
    if max(scaleMid, max(scaleNear, scaleFar)) <= .001
        || speed * midGust * midBoost < onset - .6
    {
        return Drift(hidden(), vec2f(0.), vec2f(0.), vec4f(0.), 1.);
    }

    let q = QUAD[i];
    let u = (f32(id % 4u) + .5 + .5 * q.x) * .25;
    let spanBase = select(select(3.2 + seed * 3.4, 9.5 + seed * 8.0, tier > .5), 20. + seed * 15., tier > 1.5);
    let span = min(reach * .82, spanBase);
    let distance = age * reach + (u - .5) * span;
    let meanderScale = select(select(1., 1.9, tier > .5), 3.3, tier > 1.5);
    // Keep wavelength well above the 4-quad segment step so ribbons bend in smooth S-arcs.
    let wave = seed * 53. + distance * (1.65 / max(2.8, span)) + frame.eye.w * .85;
    let curl = sin(wave);
    let sideJitter = (.55 * (strand - .5) + .48 * sin(seed * 31.)) * meanderScale;
    var xz = source.xy + along * distance + across * (curl * .34 * meanderScale + sideJitter);

    let local = gust(xz);
    // Multiply surge offset (an amplitude, never a time rate) by the local gust.
    xz += along * clamp(local - 1., -.35, .95) * (.55 * meanderScale);

    // Boulder deflection and concentrated leeward wake tail on near snakes.
    var rockWake = 0.;
    if tier < .5 && rock.z > 0. {
        let rel = xz - rock.xy;
        let down = dot(rel, along);
        let side = dot(source.xy - rock.xy, across) + .35 * sin(seed * 31.);
        let width = rock.z + .28;
        let around = 1. - smoothstep(0., width * 2.2, abs(down));
        xz += across * around * sign(side + .001) * max(0., width - abs(side));
        let behindRock = smoothstep(-.1, rock.z * .8, down) * (1. - smoothstep(rock.z * 1.6, rock.z * 6.5, down));
        let inWake = 1. - smoothstep(rock.z * .35, rock.z * 1.45, abs(dot(xz - rock.xy, across)));
        rockWake = behindRock * inWake;
    }

    let bed = driftBed(xz);
    let dist = length(xz);
    let scaleW = driftScaleWeight(dist, tier);

    let probe = select(select(2.6, 6.5, tier > .5), 14., tier > 1.5);
    let upBed = driftBed(xz - along * probe);
    let gradeHere = dot(bed.yz, along);
    let gradeUp = (bed.x - upBed.x) / probe;
    // Convex roll-overs and lips launch spindrift; concave hollows shelter snow.
    let lip = clamp((gradeUp - gradeHere) * 2.4, 0., 1.);
    let pocket = clamp((gradeHere - gradeUp) * 2.2, 0., 1.);

    let shelter = (1. - smoothstep(.08, .75, site.w))
        * (.12 + .88 * smoothstep(-.85, -.18, site.x - .35 * pocket));
    let effWind = speed * local * (1. + .28 * crest + .24 * lip + .26 * rockWake - .22 * hollow - .16 * pocket);
    // One unified saltation front threshold: quiet between gusts, active in travelling fronts.
    let pulse = smoothstep(onset, onset + max(1.9, speed * .22), effWind);

    let worldXZ = frame.eye.xz + xz;
    let lane = driftLane(worldXZ, along);
    // Ridges, lips and boulder wakes still carry streamers across lane gaps.
    let channel = mix(lane, 1., clamp(.60 * crest + .68 * lip + .80 * rockWake, 0., .92));

    // Wind-packed crust holds little loose snow at any one spot, yet collects
    // saltating grains across an exposed fetch whenever a gust front sweeps it.
    let hard = smoothstep(8., 13., source.z);
    let supply = min(1., source.w * (1.25 + .75 * crest + 9.0 * hard) + .62 * hard * smoothstep(.04, .16, source.w));
    let tierGain = select(select(1.0, .68, tier > .5), .50, tier > 1.5);
    var density = supply * shelter * pulse * channel * tierGain * scaleW * hip.w;
    density *= (1. + .45 * crest + .55 * lip + .68 * rockWake);
    density *= smoothstep(0., .16, age) * (1. - smoothstep(.66, 1., age));

    // Part around the skier's legs so near drift doesn't cut straight through boots.
    if tier < .5 {
        let off = xz - hip.xz;
        let part = dot(off, across);
        let gap = (1. - smoothstep(.18, 1.15, abs(part))) * (1. - smoothstep(.1, 2.2, abs(dot(off, along) - .32)));
        xz += across * gap * clamp(part * 6., -1., 1.) * .72;
        density *= 1. - .82 * gap;
    }

    let hereBed = select(bed, driftBed(xz), tier < .5);
    let y = hereBed.x;
    // Hold tangential loft over a convex break or ridge crest; otherwise skim low.
    let fall = max(0., site.z - y - .36 * max(0., distance));
    let loftCap = select(select(.62, 1.05, tier > .5), 1.45, tier > 1.5);
    let lee = min(loftCap, fall * (.14 + .62 * max(crest, lip)) + .22 * lip * meanderScale)
        * (1. - smoothstep(.46, 1., age));

    // Projective silhouette of a flat ground-skimming elliptical sheet (halfW across
    // the slope, halfH normal to the slope): wide when seen from above or along the
    // wind, razor-low when seen cross-wind so far sheets never stand up as tall walls.
    let halfW = select(select(.38 + .34 * seed, 1.75 + 1.35 * seed, tier > .5), 4.8 + 3.4 * seed, tier > 1.5)
        + .10 * pulse * meanderScale + .14 * rockWake;
    let halfH = select(select(.09 + .06 * seed, .18 + .11 * seed, tier > .5), .28 + .16 * seed, tier > 1.5)
        + .04 * pulse + .32 * lee;
    let clearance = select(select(.045, .09, tier > .5), .16, tier > 1.5);
    let nSlope = normalize(vec3f(-hereBed.y, 1., -hereBed.z));
    let slopeAcross = normalize(vec3f(across.x, dot(hereBed.yz, across), across.y));
    let p = vec3f(xz.x, y + clearance + halfH * (.62 + .14 * curl) + lee, xz.y);

    let view = normalize(-p);
    let v1 = dot(view, slopeAcross);
    let v2 = dot(view, nSlope);
    let sil = normalize(vec2f(-v2 * halfH, v1 * halfW) + vec2f(1e-4, 0.));
    let trans = slopeAcross * (halfW * sil.x) + nSlope * (halfH * sil.y);
    var corner = p + trans * q.y;
    let bedAtCorner = y + dot((corner - p).xz, hereBed.yz);
    corner.y = max(corner.y, bedAtCorner + .022);

    // 3D transverse crest relief: in raking sun each snake shows a bright sunlit
    // windward crest alongside a clean sky-lit flank so it reads over bright snow,
    // while in overcast murk (`sunFactor == 0`) it tracks ambient sky luminance.
    let sideDir = normalize(trans + nSlope * .01);
    let crestN = normalize(nSlope * .68 + sideDir * (q.y * .73));
    let land = terrainMap4(p);
    let svf = skyPast(land);
    let lowSun = 1. - smoothstep(.13, .26, frame.sun.y);
    let rawLit = sunPast(p, land);
    let lit = mix(rawLit, sqrt(rawLit), .65 * lowSun);
    let sunFactor = clamp(sunshine(), 0., 1.);
    let upShare = smoothstep(-.85, .65, dot(sideDir * q.y, nSlope));
    let sky = frame.ambient.rgb * svf * mix(skyOn(nSlope), skyOn(crestN), .55)
        * mix(.98, 1.14 + .12 * sunFactor, upShare)
        + vec3f(.072, .071, .063) * (1. - lit) * (.68 + .32 * nSlope.y) * sunFactor;
    let white = mix(frame.direct.rgb, vec3f(dot(frame.direct.rgb, vec3f(.3, .5, .2))), .34);
    let sunCatch = mix(.84, 1.52 + .26 * lowSun, smoothstep(-.55, .65, dot(crestN, frame.sun.xyz)));
    let key = white * lit * sunCatch;
    let color = (sky + key) * vec3f(.90, .978, 1.)
        + through(p, lit) * (1.10 + .55 * upShare) + warmLamps(p, crestN, .08) * .75;

    let tileU = select(select(1.35, 2.1, tier > .5), 3.0, tier > 1.5);
    let tileV = select(select(.62, 1.05, tier > .5), 1.55, tier > 1.5);
    let tile = vec2f(u * tileU + seed * 37., q.y * tileV + seed * 19. + curl * .11);
    let softFade = select(.05, .13, tier > .5);
    return Drift(onScreen(corner), vec2f(2. * u - 1., q.y), tile, vec4f(air(p, color), min(.64, density)), softFade);
}

@fragment fn drift_paint(t: Drift) -> @location(0) vec4f {
    let inside = saturate(1. - dot(t.uv, t.uv));
    if inside <= .01 {
        discard;
    }
    let tex = textureSample(crumbs, wrap, t.tile);
    let warp = t.tile * vec2f(1.73, 1.41) + vec2f(tex.y * .34, -tex.x * .29) + .37;
    let fine = textureSample(crumbs, wrap, warp).y;
    let wisp = smoothstep(.12, .86, .58 * tex.x + .42 * fine);
    let raw = t.tint.a * inside * sqrt(inside) * (.18 + 1.02 * wisp);
    if raw < .003 {
        discard;
    }
    let hi = vec2i(textureDimensions(zbuf)) - 1;
    let tc = clamp(vec2i(t.pos.xy), vec2i(0), hi);
    let depthHere = .06 / max(t.pos.z, .00001);
    let groundDepth = .06 / max(textureLoad(zbuf, tc, 0), .00001);
    let alpha = min(.48, raw * smoothstep(0., t.fade, groundDepth - depthHere));
    if alpha < .003 {
        discard;
    }
    return vec4f(t.tint.rgb, 1.) * alpha;
}

// Clip rings are centred ahead of the eye. A front passing behind it
// must change rings before any vertex samples the opposite, wrapped edge.
// Otherwise even an offscreen triangle can throw a long shadow.
fn slideBed(p: vec2f) -> vec3f {
    let world = frame.eye.xz + p;
    var l = 0;
    while l < 9 {
        let level = frame.levels[l];
        let local = (world - .025) / level.z - level.xy;
        if all(abs(local) < vec2f(54.)) {break;}
        l++;
    }
    let sample = slopeSample(p,l);
    return vec3f(sample.x + dug(world,l),sample.yz);
}

// A small swell under the clods. Both the height and its gradient
// vanish at the margins. The clods ride the same moving surface.
fn swell(uv: vec2f, phase: f32, t: f32) -> f32 {
    let x = uv.x;
    let y = uv.y + .10 * sin(5.*x + phase + t*2.);
    let wave = 7.*y - 6.*t + phase;
    let roll = .85 + .23*sin(wave + 2.*sin(6.*x)) + .16*sin(14.*x + wave*.7);
    let r = vec2f(x, y);
    let fall = 1. - smoothstep(.02, .93, dot(r,r));
    return roll * fall * fall;
}

struct Front {
    @builtin(position) pos: vec4f,
    @location(0) p: vec3f,
    @location(1) slope: vec2f,
    @location(2) height: f32,
}

@vertex fn front(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32) -> Front {
    return waveVertex(i,id,false);
}

@vertex fn front_shadow(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32) -> @builtin(position) vec4f {
    return waveVertex(i,id,true).pos;
}

fn waveVertex(i: u32, id: u32, shadow: bool) -> Front {
    let at = arrayLength(&sources) - 6u + id*2u;
    let head = sources[at];
    if head.w <= 0. {return Front(hidden(),vec3f(0.),vec2f(0.),0.);}
    let along = normalize(sources[at+1u].xz + vec2f(.0001,0.));
    let across = vec2f(-along.y, along.x);
    let cell = vec2u((i/6u)%16u, i/96u);
    let corner = array<vec2u,6>(vec2u(0,0),vec2u(1,0),vec2u(1,1),
        vec2u(0,0),vec2u(1,1),vec2u(0,1))[i%6u];
    let uv = vec2f(cell+corner)/vec2f(8.,6.) - 1.;
    let size = min(1.,sqrt(head.w*.12));
    let span = vec2f(.89,.79) * (.68+.32*size);
    let offset = uv * span;
    let phase = f32(id)*2.39;
    let h = .19*size*swell(uv,phase,frame.eye.w);
    let xz = head.xz + across*offset.x + along*(offset.y-.09);
    let bed = slideBed(xz);
    let rise = select(h, .6*h-.065, shadow);
    let p = vec3f(xz.x,bed.x+rise,xz.y);
    // Interpolate the slope of the swell instead of lighting each
    // triangle separately. At the edge only the bed normal remains.
    var slope = bed.yz;
    if !shadow && h > 0. {
        let dx = swell(uv+vec2f(.06,0.),phase,frame.eye.w) - swell(uv-vec2f(.06,0.),phase,frame.eye.w);
        let dy = swell(uv+vec2f(0.,.06),phase,frame.eye.w) - swell(uv-vec2f(0.,.06),phase,frame.eye.w);
        let tilt = .19*size*vec2f(dx,dy)/(.12*span);
        slope += (across*tilt.x+along*tilt.y)*(.63*smoothstep(.0,.12,h));
    }
    return Front(onScreen(p),p,slope,h);
}

@fragment fn front_paint(f: Front) -> Paint {
    let n = normalize(vec3f(-f.slope.x,1.,-f.slope.y));
    let weight = smoothstep(.005,.18,f.height);
    // Let the actual bed show through the thinning edge. The same
    // powder albedo, diffuse sun and bounced skylight as snow.wgsl.
    let grain = hash(floor(f.pos.xy));
    let samples = covered(weight*(.89+.10*grain),grain);
    if samples == 0u {discard;}
    let lit = softSunlight(f.p,n,.5);
    let sky = frame.ambient.rgb*skyOn(n)
        + vec3f(.072,.071,.063)*(1.-lit)*(.58+.42*n.y)*sunshine();
    let key = frame.direct.rgb * sunOn(dot(n,frame.sun.xyz)) * lit;
    let snow = vec3f(.89,.972,1.)*(sky+key+warmLamps(f.p,n,.07));
    return Paint(vec4f(air(f.p,snow*(1.-.11*weight)),0.),samples);
}

// Turn over loose chips as the sliding snow runs beneath them. Keep
// only the large ones in the distance. Reuse the spray clod painter.
@vertex fn roller(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32) -> Speck {
    let finger = id / 72u;
    let at = arrayLength(&sources) - 6u + 2u*finger;
    let head = sources[at];
    let seed = fract((f32(id)+.5)*vec3f(.7548777,.5698403,.4142136));
    let thin = max(.55*frame.effects.w, smoothstep(10.,25.,length(head.xyz)));
    if head.w <= 0. || seed.x < .74*thin {
        return Speck(hidden(),vec2f(0.),vec3f(0.),vec3f(0.));
    }
    let velocity = sources[at+1u].xz;
    let along = normalize(velocity + vec2f(.0001,0.));
    let across = vec2f(-along.y,along.x);
    let cycle = seed.y + frame.eye.w*(1.2+seed.z*1.5);
    let age = fract(cycle);
    let random = fract(seed*vec3f(43.3,19.7,71.5) + floor(cycle)*vec3f(.39,.61,.77));
    let size = min(1.,sqrt(head.w*.12));
    let radius = (.014+.048*seed.x*seed.x)*(.7+.3*size);
    let side = (random.y-.5)*1.41 + (random.z-.5)*age*.26;
    // A few clods shed speed and settle. The derivative of the lag
    // reaches the speed of the front, leaving these at rest in the cut.
    let shed = random.x < .27;
    let seconds = 1./(1.2+seed.z*1.5);
    let slowing = max(0.,age-.25);
    let drift = min(slowing,.50);
    let lag = select(.33*age,length(velocity)*seconds*(drift*drift+slowing-drift),shed);
    let off = vec2f(side,.56-.81*random.z) * (.68+.32*size) - vec2f(0.,lag);
    let xz = head.xz + across*off.x + along*(off.y-.09);
    let bed = slideBed(xz);
    let uv = off / (vec2f(.89,.79)*(.68+.32*size));
    let h = .19*size*swell(uv,f32(finger)*2.39,frame.eye.w);
    // One ballistic hop and a shorter rebound before settling.
    let flight = .18+.18*random.x;
    let time = age*seconds;
    let hop = select(time,time-flight,time>flight);
    let duration = select(flight,flight*.48,time>flight);
    let bounce = 4.905*hop*max(0.,duration-hop);
    let p = vec3f(xz.x,bed.x+h+radius*.42+bounce*size,xz.y);
    let turn = seed.y*6.28 + (random.x-.5)*14.*age*(2.-age);
    let axis = vec2f(cos(turn),sin(turn));
    let q = QUAD[i];
    let local = axis*q.x + vec2f(-axis.y,axis.x)*q.y*(.66+.34*random.y);
    let corner = p+radius*(local.x*normalize(frame.inverse[0].xyz)+local.y*normalize(frame.inverse[1].xyz));
    let face = normalize(vec3f(-bed.y,1.,-bed.z) + vec3f(axis.x,.1,axis.y)*.9);
    let lit = openSun(p);
    let color = snowLight(face,lit,0.,.03,.09) * (.78+.29*random.z);
    let cover = smoothstep(0.,.09,age)*(1.-smoothstep(.78,1.,age))*smoothstep(0.,1.,head.w);
    return Speck(onScreen(corner),q,air(p,color),vec3f(cover,random.x,1.));
}

// Fines loft behind the rolling front, lose height and settle in its wake.
@vertex fn tumble(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32) -> Drift {
    let at = arrayLength(&sources)-6u+2u*(id/32u);
    let head = sources[at];
    if head.w <= 0. {return Drift(hidden(),vec2f(0.),vec2f(0.),vec4f(0.),.14);}
    let v = sources[at+1u].xyz;
    let along = normalize(v.xz + vec2f(.0001,0.));
    let across = vec2f(-along.y,along.x);
    let seed = fract(f32(id)*vec3f(.618034,.41421,.7398)+.31);
    let age = fract(seed.y+frame.eye.w*(1.32+.2*seed.z));
    let size = .55 + .45*min(1.,sqrt(.12*head.w));
    let back = (-.12+age*age*min(3.65,.81*length(v.xz)))*size;
    let offset = across*((seed.x-.5)*size*(1.13+.46*age))-along*back;
    let xz = head.xz+offset;
    let r = (.22+.29*age+.16*seed.z)*size;
    let h = (.12+.20*sin(3.14*age)+.12*seed.x-.10*age)*size;
    let p = vec3f(xz.x,slideBed(xz).x+h,xz.y);
    let q = QUAD[i];
    let turn = seed.x*6.+age;
    let tangent = vec2f(cos(turn),sin(turn));
    let local = tangent*q.x+vec2f(-tangent.y,tangent.x)*q.y;
    let corner = p+r*(local.x*normalize(frame.inverse[0].xyz)+local.y*normalize(frame.inverse[1].xyz));
    let lit = openSun(p);
    let bed = normalize(vec3f(-grid.lean.x,1.,-grid.lean.y));
    let color = snowLight(bed,lit,0.,.92,.8)+through(p,lit)*.45;
    let opacity = smoothstep(0.,1.8,head.w)*smoothstep(1.,2.5,length(p));
    let veil = .24*smoothstep(0.,.10,age)*(1.-smoothstep(.22,1.,age));
    return Drift(onScreen(corner),q,seed.xy*13.+q*.42,vec4f(air(p,color*1.13),opacity*veil),.14);
}

@fragment fn tumble_paint(t:Drift) -> @location(0) vec4f {
    let tex = textureSample(crumbs,wrap,t.tile);
    return powder(t, .15+1.35*tex.x);
}

@fragment fn shaken_paint(t:Drift) -> @location(0) vec4f {
    let tex = textureSample(crumbs,wrap,t.tile);
    return powder(t, .61+.22*tex.x+.21*tex.y);
}

fn powder(t: Drift, density: f32) -> vec4f {
    let d = .06/max(t.pos.z,.00001);
    let scene = .06/max(textureLoad(zbuf,vec2i(t.pos.xy),0),.00001);
    let inside = saturate(1.-dot(t.uv,t.uv));
    let alpha = t.tint.a*inside*inside*density*smoothstep(0.,.14,scene-d);
    return vec4f(t.tint.rgb,1.)*alpha;
}

// A branchful leaves together. Split it along a few seams first. The
// crumbs drift apart more slowly than the powder picked up by the wind.
@vertex fn falling(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32) -> Speck {
    let at = arrayLength(&sources) - 6u - 3u*(id/24u+1u);
    let core = sources[at];
    let age = sources[at+1u].w;
    let info = sources[at+2u];
    if age >= info.x+.03 {
        return Speck(hidden(),vec2f(0.),vec3f(0.),vec3f(0.));
    }
    let k = f32(id%24u);
    let seed = fract((k+info.z)*vec3f(.7548777,.5698403,.4142136));
    let split = smoothstep(.055,.33,age);
    let wide = clamp(sqrt(core.w),.4,1.8);
    let radius = (.013+.042*seed.x*seed.x)*wide*(1.-.26*split);
    let v = fract((floor(k*.25)+info.z)*vec3f(.5698,.235,.7548))-.5;
    let off = (v*(.12+.42*age)+(seed-.5)*(.085+.20*split))*wide
        + vec3f(0., (.5-seed.x)*min(age,.6)*.7, 0.);
    let p = core.xyz + off;
    let turn = seed.z*6.28 + (seed.y-.5)*age*13.;
    let axis = vec2f(cos(turn),sin(turn));
    let q = QUAD[i];
    let local = axis*q.x + vec2f(-axis.y,axis.x)*q.y*(.64+.35*seed.y);
    let corner = p+radius*(local.x*normalize(frame.inverse[0].xyz)+local.y*normalize(frame.inverse[1].xyz));
    let face = normalize(vec3f(axis.x,1.18,axis.y));
    let lit = openSun(p);
    let color = snowLight(face,lit,0.,.05,.1) * (.76+.16*seed.z);
    let cover = smoothstep(0.,.05,age)*smoothstep(-.03,.025,info.x-age)*smoothstep(.15,.55,length(p));
    return Speck(onScreen(corner),q,air(p,color),vec3f(cover,seed.x,1.));
}

// In the veil, without writing a hard edge into the depth used to
// composite it. Otherwise each clod punches a hole through its own mist.
@fragment fn falling_paint(t: Speck) -> @location(0) vec4f {
    let flake = textureSample(crumbs,wrap,t.uv*.27+t.how.y*8.).x;
    let cut = chip(t.uv, t.how.y);
    let depth = mix(cut.x,.75-length(t.uv),.48) + .28*(flake-.5);
    let inside = smoothstep(-.16,.26,depth);
    let color = t.color * (.79+.13*flake+.21*depth+.13*dot(t.uv,vec2f(.4,.7)));
    let d = .06/max(t.pos.z,.00001);
    let scene = .06/max(textureLoad(zbuf,vec2i(t.pos.xy),0),.00001);
    return vec4f(color,1.)*(t.how.x*inside*smoothstep(0.,.035,scene-d));
}

@vertex fn shaken(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32) -> Drift {
    let at = arrayLength(&sources) - 6u - 3u*(id/3u+1u);
    let core = sources[at];
    let wind = sources[at+1u];
    let info = sources[at+2u];
    let seed = fract((f32(id%3u)+info.z)*vec3f(.33333,.41421,.7398));
    let age = wind.w;
    // The fines start at the same height, fall more slowly and keep
    // settling after the core has reached the ground.
    let flight = min(age,info.x);
    let dust = min(info.x,age*(.35+.58*seed.x));
    let lift = max(0.,4.905*(flight*flight-dust*dust));
    let swept = age-dust;
    let p = core.xyz+vec3f(0.,lift,0.)+wind.xyz*(.5*swept*swept/(1.+swept))
        + (seed.yzx-.5)*(.22+.44*age);
    // Limit screen area when several loads cross the lens together.
    let r = min((.24+.11*seed.y+.17*age)*clamp(sqrt(core.w),.6,1.35),.14*length(p));
    let q = QUAD[i];
    let corner = p+r*(q.x*normalize(frame.inverse[0].xyz)+q.y*normalize(frame.inverse[1].xyz)*(1.+.64*flight));
    let lit = openSun(p);
    let color = snowLight(vec3f(0.,1.,0.),lit,0.,.92,.8)+through(p,lit)*.45;
    let opacity = .41*smoothstep(.65,1.7,length(p))*smoothstep(0.,.13,age)*(1.-smoothstep(info.x*.86,info.x+.67,age));
    let roll = seed.z*6.28 + .8*age;
    let axis = vec2f(cos(roll), sin(roll));
    let tile = seed.xy*13. + 1.24*(axis*q.x + vec2f(-axis.y,axis.x)*q.y);
    return Drift(onScreen(corner),q,tile,vec4f(air(p,color*1.02),opacity),.14);
}
