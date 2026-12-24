// Draws thrown snow as solid, sunlit pieces that cast shadows. Every piece
// writes depth and covers whole samples, so the order they come in does not
// matter and a sheet stays crisp instead of melting into fog.
struct Flake {
    p: vec4f,
    info: vec4f,
    v: vec4f,
}

const CRYSTAL = 3.;
const WIND = 4.;
// Width of the crumb texture on the snow, m.
const TILE = .36;

@group(0) @binding(1) var terrain: texture_2d_array<f32>;
// What skiers dug and piled up, in 5 cm and 20 cm cells. See trails.rs.
@group(0) @binding(3) var pressed: texture_2d<f32>;
@group(0) @binding(6) var around: sampler;
@group(0) @binding(8) var pressed_far: texture_2d<f32>;
@group(2) @binding(0) var<storage, read> flakes: array<Flake>;
@group(2) @binding(1) var crumbs: texture_2d<f32>;
@group(2) @binding(2) var wrap: sampler;

struct Piece {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    // Place in the crumb texture, crumbled 0 to 1, sunlight that arrives.
    @location(1) cut: vec4f,
    @location(2) @interpolate(flat) right: vec3f,
    @location(3) @interpolate(flat) up: vec3f,
    // Solid, wet, random number, coverage.
    @location(4) @interpolate(flat) how: vec4f,
    @location(5) p: vec3f,
    // Height above the snow.
    @location(6) over: f32,
}

const QUAD = array<vec2f, 6>(vec2f(-1, -1), vec2f(1, -1), vec2f(-1, 1), vec2f(-1, 1), vec2f(1, -1), vec2f(1, 1));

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

fn hidden() -> vec4f {
    return vec4f(-3., -3., 0., 1.);
}

fn piece(i: u32, instance: u32, right: vec3f, up: vec3f, push: vec3f) -> Piece {
    let f = flakes[instance];
    let kind = floor(f.info.y);
    let solid = kind == 2.;
    var r = f.p.w;
    var p = f.p.xyz;
    var crumbled = f.info.w;
    let floorY = ground(p.xz);
    // Landed snow stays where it fell and sinks into the surface.
    let under = floorY + r * select(.15, .45, solid) - p.y;
    if under > 0. {
        p.y += under;
        crumbled = select(saturate(crumbled + under * 3.5), crumbled, solid);
        r *= 1. - select(0., smoothstep(.2, 1.6, under), solid);
    }
    var out: Piece;
    out.pos = hidden();
    if (!solid && crumbled >= 1.) || r < .001 {
        return out;
    }
    let flow = vec2f(dot(f.v.xyz, right), dot(f.v.xyz, up));
    let speed = length(flow);
    var dir = flow / max(speed, .001);
    let turn = f.info.z * 6.283 + select(0., frame.eye.w * (9. * f.info.z - 4.5), solid && under <= 0.);
    if solid || speed < .3 {
        dir = vec2f(cos(turn), sin(turn));
    }
    let long = select(1.15 + min(1.35, speed * .17), 1., solid);
    let axis = dir.x * right + dir.y * up;
    let side = dir.x * up - dir.y * right;
    let q = QUAD[i];
    let corner = p + (q.x * long * axis + q.y * side) * r + push * r;
    out.pos = frame.vp * vec4f(corner, 1.);
    out.uv = q;
    out.p = corner;
    // Specks keep their size whatever the size of the lump, and are drawn out
    // along the path.
    let scale = r / TILE;
    out.cut = vec4f(q * vec2f(scale * .5 * long, scale) + vec2f(f.info.z * 17.3, f.info.z * 41.7), crumbled, 1.);
    out.right = axis;
    out.up = side;
    out.how = vec4f(f32(solid), fract(f.info.y) * 2., f.info.z, f.info.x);
    out.over = corner.y - floorY;
    return out;
}

@vertex fn lump(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> Piece {
    var out = piece(i, instance, normalize(frame.inverse[0].xyz), normalize(frame.inverse[1].xyz), vec3f(0.));
    if out.pos.x > -2.9 || out.pos.w != 1. {
        let r = flakes[instance].p.w;
        // Look past the lump itself, so only the rest of the sheet shades it.
        out.cut.w = clearOfSlope(out.p) * sunlight(out.p + frame.sun.xyz * (.02 + r * 1.1), vec3f(0.));
    }
    return out;
}

// The same pieces seen from the sun, set back so they do not shade themselves.
@vertex fn lump_shadow(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> Piece {
    let x = normalize(cross(frame.sun.xyz, vec3f(0., 1., 0.)));
    return piece(i, instance, x, cross(x, frame.sun.xyz), -.5 * frame.sun.xyz);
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

struct Cut {
    // Share of the area that snow covers here, and how much of this spot.
    dense: f32,
    share: f32,
    tex: vec4f,
}

// A lump is a crowd of specks. Its density falls off outward and with age, and
// the specks go one by one, so it frays into grains and never turns to haze.
fn cutout(t: Piece) -> Cut {
    let dome = 1. - dot(t.uv, t.uv);
    let tex = textureSample(crumbs, wrap, t.cut.xy);
    let texels = fwidth(t.cut.x) * f32(textureDimensions(crumbs).x);
    if t.how.x > .5 {
        let body = chip(t.uv, t.how.z).x;
        return Cut(1., saturate(body / max(fwidth(body), .02) + .5), tex);
    }
    let age = t.cut.z;
    // Settling snow meets the surface in a ragged line.
    let touch = smoothstep(-.03, .05, t.over + .05 * (tex.x - .5));
    let dense = saturate((1.12 * dome + 1.15 * (tex.x - .55)) * (1.05 - age * age) - .5 * age) * touch;
    // Where a pixel holds several specks, cover part of it instead.
    let blur = smoothstep(1.2, 4., texels);
    let speck = saturate((tex.y - 1. + dense) / max(.10, .06 * texels) + .5 * step(.02, dense));
    return Cut(dense, mix(speck, dense, blur), tex);
}

@fragment fn mask(t: Piece) {
    // Thin snow lets part of the light through.
    if cutout(t).share < .12 + .76 * hash(floor(t.pos.xy) + t.how.z * 97.) {
        discard;
    }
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

// Shaded like the snow it came from: warm where the sun lands, sky blue where
// it does not. Loose snow is lit from all round, so in the shade it stays a
// little brighter than the slope. Darker than the slope it would be smoke.
// Light leaks through grains, so no side is ever darker than `least`.
fn snowLight(n: vec3f, lit: f32, wet: f32, least: f32) -> vec3f {
    let sun = frame.sun.xyz;
    let bounce = dot(n, normalize(vec3f(-sun.x, .85, -sun.z)));
    let around = dot(frame.ambient.rgb, vec3f(.3)) * (1. - .75 * lit) * (1. - .85 * frame.sun.w);
    let sky = frame.ambient.rgb * (.92 + .36 * n.y + .22 * bounce) + around * vec3f(.62, .84, .96) * (.72 + .5 * n.y);
    let key = frame.direct.rgb * lit * mix(least, 1., smoothstep(-.18, .62, dot(n, sun)));
    return (sky + key) * (vec3f(.93, .985, 1.) - wet * vec3f(.23, .18, .12));
}

@fragment fn lump_paint(t: Piece) -> Paint {
    let c = cutout(t);
    let samples = covered(c.share * t.how.w + .24 * (hash(floor(t.pos.xy) + t.how.z * 311.) - .5), t.how.z);
    if samples == 0u || c.share < .03 {
        discard;
    }
    let solid = t.how.x;
    // Mostly the light of the whole sheet: shading each lump as a ball would
    // turn it into popcorn. Solid clumps do have faces.
    var tilt = t.uv * .42 + (c.tex.zw - .5) * .9;
    if solid > .5 {
        let cut = chip(t.uv, t.how.z);
        tilt = select(vec2f(.12, .2), cut.yz * .8, cut.x < .45);
    }
    let toward = normalize(cross(t.right, t.up));
    let facing = select(-toward, toward, dot(toward, t.p) < 0.);
    let n = normalize(t.right * tilt.x + t.up * tilt.y + facing * sqrt(max(.10, 1. - dot(tilt, tilt))));
    let wet = t.how.y;
    var color = snowLight(n, t.cut.w, wet, mix(.62, .4, solid)) * (.80 + .30 * c.tex.z);
    // The sun shines through where the snow is thin.
    let behind = pow(saturate(dot(normalize(t.p), frame.sun.xyz) * .6 + .4), 3.);
    color += frame.direct.rgb * t.cut.w * behind * (1. - c.dense) * .9 * (1. - .5 * wet) * (1. - solid);
    return Paint(vec4f(air(t.p, color), 0.), samples);
}

struct Speck {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) color: vec3f,
    @location(2) @interpolate(flat) how: vec2f,
}

@vertex fn grain(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> Speck {
    let f = flakes[instance];
    let kind = floor(f.info.y);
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
            let under = floorY + .004 - p.y;
            if under > 0. {
                // Down on the snow: it stops, and is soon part of it.
                p.y = floorY + .004;
                v = vec3f(0.);
                cover *= 1. - smoothstep(.05, .9, under);
            }
        }
    }
    if cover < .03 {
        return Speck(hidden(), vec2f(0.), vec3f(0.), vec2f(0.));
    }
    let right = normalize(frame.inverse[0].xyz);
    let up = normalize(frame.inverse[1].xyz);
    let clip = frame.vp * vec4f(p, 1.);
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
    if speed < .2 {
        dir = vec2f(cos(random * 6.283), sin(random * 6.283));
    }
    // A short exposure draws each grain out along its path.
    var trail = min(speed * .0045, 2.5 * r) * select(1., .3, kind == 5.);
    if kind == WIND {
        trail = min(speed * .005, .09);
    }
    let q = QUAD[i];
    let corner = p + (dir.x * right + dir.y * up) * q.x * (r + trail) + (dir.x * up - dir.y * right) * q.y * r;
    let lit = clearOfSlope(p) * sunlight(p + frame.sun.xyz * .05, vec3f(0.));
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
    return Speck(frame.vp * vec4f(corner, 1.), q, air(p, color), vec2f(cover, random));
}

@fragment fn grain_paint(t: Speck) -> Paint {
    // Uneven thresholds keep faint grains from all vanishing at once.
    let share = t.how.x + (hash(floor(t.pos.xy) + t.how.y * 311.) - .5) * .25;
    let samples = covered(share * step(dot(t.uv, t.uv), 1.1), t.how.y);
    if samples == 0u {
        discard;
    }
    return Paint(vec4f(t.color, 0.), samples);
}
