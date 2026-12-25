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
const WIND = 4.;
// Width of the crumb texture on the snow, m.
const TILE = .62;

@group(0) @binding(1) var terrain: texture_2d_array<f32>;
// What skiers dug and piled up, in 5 cm and 20 cm cells. See trails.rs.
@group(0) @binding(3) var pressed: texture_2d<f32>;
@group(0) @binding(6) var around: sampler;
@group(0) @binding(8) var pressed_far: texture_2d<f32>;
// The layouts of spawn.wgsl.
@group(2) @binding(0) var<storage, read> puffs: array<Puff>;
@group(2) @binding(1) var<storage, read> flakes: array<Flake>;
@group(2) @binding(2) var<storage, read> order: array<u32>;
@group(2) @binding(3) var<storage, read> grid: Grid;
@group(2) @binding(4) var crumbs: texture_2d<f32>;
@group(2) @binding(5) var wrap: sampler;

const QUAD = array<vec2f, 4>(vec2f(-1, -1), vec2f(1, -1), vec2f(-1, 1), vec2f(1, 1));

// Height change by skiers at a point of the hill, as fine as ring `l` shows it.
fn dug(p: vec2f, l: i32) -> f32 {
    if l < 2 {
        let side = .05 * f32(textureDimensions(pressed).x);
        return textureSampleLevel(pressed, around, p / side, 0.).x;
    }
    if l > 3 {return 0.;}
    let side = .2 * f32(textureDimensions(pressed_far).x);
    return textureSampleLevel(pressed_far, around, p / side, 0.).x;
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

// Sun past trees, rocks, slopes and clouds. Only the wide shadow map knows them
// and not the spray, which has its own way to shade itself.
fn openSun(p: vec3f) -> f32 {
    let q = frame.lights[1] * vec4f(p, 1.);
    let open = clearOfSlope(p) * terrainLight(p);
    if max(abs(q.x), abs(q.y)) > .98 || q.z <= 0. || q.z >= 1. {
        return open;
    }
    let uv = q.xy * vec2f(.5, -.5) + .5;
    let step = 1.2 / vec2f(textureDimensions(shadows));
    var light = 0.;
    for (var k = 0; k < 4; k++) {
        let at = uv + step * vec2f(f32(k & 1) - .5, f32(k>>1) - .5) * 1.6;
        light += .25 * textureSampleCompareLevel(shadows, comparison, at, 1, q.z + .0009);
    }
    return open * light;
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
    // Stretched a little along the way it flies.
    let flow = vec2f(dot(f.v.xyz, right), dot(f.v.xyz, up));
    let speed = length(flow);
    let turn = f.info.y * 6.283;
    let dir = normalize(mix(vec2f(cos(turn), sin(turn)), flow / max(speed, .001), smoothstep(.4, 2., speed)));
    // Fresh from the ski it is a roll of snow, later a curtain that falls.
    let old = smoothstep(.15, .75, f.info.z);
    // A thin veil is drawn out along its way, as grains that fly together are.
    let thin = (1. - packed(f.info.x)) * min(1., speed * .25);
    let long = 1. + min(1.1, speed * .011 / max(r, .02)) + .45 * old + .9 * thin;
    let axis = dir.x * right + dir.y * up;
    let side = dir.x * up - dir.y * right;
    let q = QUAD[i];
    let corner = p + (q.x * long * axis + q.y * side) * r;
    out.pos = onScreen(corner);
    out.uv = q;
    // The grain of the snow keeps its size, whatever the size of the puff.
    out.tile = q * vec2f(mix(.55, .32, old) * long, 1.) * r / TILE + vec2f(f.info.y * 17.3, f.info.y * 41.7);
    // Finer near the camera, where it would turn into flakes.
    let near = clamp(length(p) / 3.6, .3, 1.);
    out.grain = q * vec2f(long, 1.) * r / (.55 * TILE * near) + vec2f(f.info.y * 31.7, f.info.y * 11.3);
    out.p = corner;
    out.over = corner.y - ground(corner.xz);
    out.right = axis;
    out.up = side;
    out.light = f.light;
    out.sky = f.v.w;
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
    // Half of them, each twice as thick, make the same shadow.
    var f = puffs[instance];
    if fract(f.info.y * 37.3) < .5 {
        return nothing();
    }
    f.info.x *= 2.;
    let x = normalize(cross(frame.sun.xyz, vec3f(0., 1., 0.)));
    return body(i, f, x, cross(x, frame.sun.xyz));
}

// 0 for a veil of grains, 1 for a handful of snow.
fn packed(depth: f32) -> f32 {
    return smoothstep(.06, .4, depth);
}

// Optical depth of a puff at a point of it. A puff is a handful of thrown snow
// and no ball: `billow` tears its outline, and only many together are solid.
fn depth(t: Soft, billow: f32) -> f32 {
    let dome = saturate(1. - dot(t.uv, t.uv));
    let touch = smoothstep(-.02, .07, t.over + .06 * (billow - .5));
    let torn = saturate(1.5 * dome + 1.25 * billow - 1.15) * smoothstep(0., .5, dome);
    // Thin snow is an even veil. Torn as well, it would lie there in clumps.
    return t.how.x * 2.2 * mix(.9 * dome * dome, torn, packed(t.how.x)) * touch;
}

@fragment fn mask(t: Soft) {
    let billow = textureSample(crumbs, wrap, t.tile).x;
    // Snow in the air lets part of the light through, a thin veil nearly all.
    if smoothstep(.1, .9, 1. - exp(-.9 * depth(t, billow))) < .02 + .98 * hash(floor(t.pos.xy) + t.how.y * 97.) {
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

// Brighter than the slope it came from, in the sun and in the shade: light finds
// its way through loose snow from all sides. Darker than the slope, or beige
// where sun and shade mix, it would be smoke. `least` is the light on the side
// that faces away.
fn snowLight(n: vec3f, lit: f32, wet: f32, least: f32) -> vec3f {
    let sun = frame.sun.xyz;
    let bounce = dot(n, normalize(vec3f(-sun.x, .85, -sun.z)));
    let around = dot(frame.ambient.rgb, vec3f(.3)) * (1. - .55 * lit) * (1. - .85 * frame.sun.w);
    let sky = frame.ambient.rgb * (1.02 + .22 * n.y + .16 * bounce) + around * vec3f(.62, .84, .96) * (.9 + .28 * n.y);
    // On its way through, warm light turns white.
    let white = mix(frame.direct.rgb, vec3f(dot(frame.direct.rgb, vec3f(.3, .5, .2))), .55);
    // Deeper in it is the blue that gets through, as in the wall of a trench.
    let deep = mix(vec3f(.78, .95, 1.16), vec3f(1.), smoothstep(.3, .95, lit));
    let key = white * deep * lit * mix(least, 1., smoothstep(-.3, .8, dot(n, sun)));
    return (sky + key) * (vec3f(.95, .99, 1.) - wet * vec3f(.23, .18, .12));
}

@fragment fn puff_paint(t: Soft) -> @location(0) vec4f {
    let tex = textureSample(crumbs, wrap, t.tile);
    let old = smoothstep(.15, .7, t.how.z);
    // Where it is thin it is grains with air between, not haze.
    let fine = textureSample(crumbs, wrap, t.grain).y;
    let through = depth(t, tex.x);
    var share = 1. - exp(-through);
    share = mix(share, smoothstep(-.3, .3, share + fine - 1.), .85 * (1. - share * share));
    if share < .004 {
        discard;
    }
    // Shaded first as part of the whole spray, then as a billow of its own.
    let toward = normalize(cross(t.right, t.up));
    let facing = select(-toward, toward, dot(toward, t.p) < 0.);
    let dome = saturate(1. - dot(t.uv, t.uv));
    let tilt = t.uv * .75 + (tex.zw - .5) * 1.1;
    let own = t.right * tilt.x + t.up * tilt.y + facing * (.35 + .5 * dome);
    let n = normalize(own * mix(.42, .2, old) + t.light.xyz * 1.25 + vec3f(0., .12, 0.));
    // The last sun of the day shines through the length of it. Dark against a bright slope it
    // would be smoke.
    let low = 1. - smoothstep(.13, .24, frame.sun.y);
    let sun = mix(t.light.w, sqrt(t.light.w), .7 * low);
    var color = snowLight(n, sun, t.how.w, .56 + .24 * low) * mix(.84, 1., t.sky);
    // Against the sun its thin edges glow.
    let behind = pow(saturate(dot(normalize(t.p), frame.sun.xyz) * .6 + .4), 3.);
    color += frame.direct.rgb * sun * behind * (1. - share) * .7 * (1. - .5 * t.how.w);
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
    if kind <= WIND {
        let floorY = ground(p.xz);
        if kind == WIND {
            // Ribbons that snake across the slope, thin at their edges.
            let along = normalize(v.xz + vec2f(.0001, 0.));
            let w = p.xz + frame.eye.xz;
            let q = vec2f(dot(w, vec2f(-along.y, along.x)), dot(w, along));
            let ribbon = noise(vec2f(q.x * .9 + 1.4 * noise(q * .22 - frame.eye.w * .3), q.y * .12 - frame.eye.w * .9));
            cover *= smoothstep(.48, .78, ribbon);
            p.y = floorY + .01 + f.p.y * .16 * ribbon;
            // Follow the slope, or the streaks would cut into it.
            let ahead = p.xz + along * .4;
            v.y = (ground(ahead) - floorY) * 2.5 * length(v.xz);
        } else {
            let rest = floorY + max(.004, .4 * r);
            let under = rest - p.y;
            if under > 0. {
                // Down on the snow: it stops, and is soon part of it.
                p.y = rest;
                v = vec3f(0.);
                cover *= 1. - smoothstep(.05, .9, under);
                r *= 1. - select(0., smoothstep(.1, .9, under), clod);
            }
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
    var trail = min(speed * .0045, 1.4 * r) * select(1., .3, kind == 5.) * f32(!clod);
    if kind == WIND {
        trail = min(speed * .005, .09);
    }
    let q = QUAD[i];
    let corner = p + (dir.x * right + dir.y * up) * q.x * (r + trail) + (dir.x * up - dir.y * right) * q.y * r;
    // The body of the spray shades the grains in and behind it.
    let sun = frame.sun.xyz;
    let through = .25 * (thick(p + sun * .15) + thick(p + sun * .4)) + .4 * thick(p + sun * .8);
    let lit = openSun(p) * exp(-.5 * through);
    let view = normalize(p);
    // Each grain shows the sun one of its faces.
    let face = normalize(vec3f(random - .5, .1 + .7 * fract(random * 7.13), fract(random * 31.7) - .5));
    var color = snowLight(face, lit, wet, .5);
    let behind = pow(saturate(dot(view, frame.sun.xyz) * .6 + .4), 3.);
    color += frame.direct.rgb * lit * behind * 1.1;
    // Now and then a face flashes.
    let spin = fract(random * 53.7 + frame.eye.w * (2.5 + 5. * fract(random * 13.3)));
    let flash = smoothstep(.93, 1., spin) * min(1., 3. * pixel / r);
    color += vec3f(1., .96, .84) * lit * f.v.w * 5. * flash * frame.direct.w / 16.;
    return Speck(onScreen(corner), q, air(p, color), vec3f(cover, random, f32(clod)));
}

@fragment fn grain_paint(t: Speck) -> Paint {
    var inside = step(dot(t.uv, t.uv), 1.1);
    var color = t.color;
    if t.how.z > .5 {
        let cut = chip(t.uv, t.how.y);
        inside = saturate(cut.x / max(fwidth(cut.x), .02) + .5);
        color *= .86 + .18 * dot(cut.yz, vec2f(.4, .9)) * step(cut.x, .5);
    }
    // Uneven thresholds keep faint grains from all vanishing at once.
    let share = t.how.x + (hash(floor(t.pos.xy) + t.how.y * 311.) - .5) * .25;
    let samples = covered(share * inside, t.how.y);
    if samples == 0u {
        discard;
    }
    return Paint(vec4f(color, 0.), samples);
}
