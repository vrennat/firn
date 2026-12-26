// The skier: skinning, cloth, plastic, metal, glass, skin, hair and the snow
// that sticks to them. Drawn once for each skier with a rig and a table of
// materials of its own.

struct Material {
    main: vec3f,
    gloss: f32,
    second: vec3f,
    metal: f32,
    trim: vec3f,
    pattern: f32,
    weave: f32,
    folds: f32,
    sheen: f32,
    seam: f32,
    // Lowest and highest point of the piece, its pattern's size, and half the
    // width of its piping. Below zero the trim is an area and not a line.
    span: vec4f
}

struct Skier {
    // Place of the rig before the camera, and snow on the clothes.
    origin: vec4f,
    // Opacity, spare, snow from a fall, wearer of the camera.
    state: vec4f,
    visibility: vec4f,
    bones: array<array<vec4f, 2>, 96>,
    table: array<Material, 31>,
    cloth: Cloth
}

@group(2) @binding(0) var<uniform> skier: Skier;

const SHELL = 1u;
const NYLON = 2u;
const KNIT = 3u;
const FLEECE = 4u;
const LEATHER = 5u;
const SKIN = 6u;
const HAIR = 7u;
const MIRROR = 8u;
// Skin with a drawn face, eyeballs, and hair in locks.
const VISAGE = 9u;
const EYE = 10u;
const LOCKS = 11u;

// Centroid keeps every value inside its triangle. Outside, on a thin edge, one
// wild gloss is enough for a pixel that blooms into a white ball.
struct Body {
    @invariant @builtin(position) pos: vec4f,
    @location(0) @interpolate(perspective, centroid) p: vec3f,
    @location(1) @interpolate(perspective, centroid) n: vec3f,
    @location(2) @interpolate(perspective, centroid) bind: vec3f,
    @location(3) @interpolate(perspective, centroid) cloth: vec2f,
    @location(4) @interpolate(perspective, centroid) edge: vec4f,
    // Light from around, readiness for snow, squeeze at a joint, under lens.
    @location(5) @interpolate(perspective, centroid) state: vec4f,
    @location(6) @interpolate(flat) slot: u32,
    @location(7) @interpolate(perspective, centroid) ledge: f32,
    @location(8) @interpolate(flat) visible: f32,
    // Ripples of the wind in the cloth: phase and depth.
    @location(9) @interpolate(perspective, centroid) wave: vec2f
}

fn turned(q: vec4f, v: vec3f) -> vec3f {
    return v + 2. * cross(q.xyz, cross(q.xyz, v) + q.w * v);
}

@vertex fn dressed(@location(0) pos: vec3f, @location(1) n: vec4f, @location(2) cloth: vec2f,
@location(3) edge: vec4f, @location(4) slot: vec4u, @location(5) j: vec4u, @location(6) wt: vec4f) -> Body {
    let a = skier.bones[j.x];
    let b = skier.bones[j.y];
    let c = skier.bones[j.z];
    let d = skier.bones[j.w];
    let near = dot(a[0], b[0]);
    let w = vec4f(wt.x, select(wt.y, -wt.y, near < 0.), select(wt.z, -wt.z, dot(a[0], c[0]) < 0.), select(wt.w, -wt.w, dot(a[0], d[0]) < 0.));
    var real = a[0] * w.x + b[0] * w.y + c[0] * w.z + d[0] * w.w;
    var dual = a[1] * w.x + b[1] * w.y + c[1] * w.z + d[1] * w.w;
    let size = inverseSqrt(max(dot(real, real), 1e-10));
    real *= size;
    dual *= size;
    dual -= real * dot(real, dual);
    let moved = 2. * (real.w * dual.xyz - dual.w * real.xyz + cross(real.xyz, dual.xyz));
    let wind = blown(pos, n.xyz, real, turned(real, n.xyz), cloth, slot.x, j, wt);
    let p = skier.origin.xyz + turned(real, pos) + moved + wind.by;
    // Cloth between two bones that have turned against each other crumples.
    let squeeze = saturate(16. * wt.x * wt.y * (1. - abs(near)));
    return Body(onScreen(p), p, wind.n, pos, cloth, edge * vec4f(.25, .25, .25, 1.),
        vec4f(n.w, f32(slot.y) / 255., squeeze, f32(slot.z)), slot.x, n.y, skier.visibility[slot.w], wind.wave);
}

// Fades by leaving out samples, so that nothing has to be sorted.
fn veil(t: Body) -> u32 {
    let at = t.pos;
    var solid = skier.state.x * t.visible;
    let worn = frame.shot.x * skier.state.w;
    if worn > 0. {
        let visible = (1. - smoothstep(.1, .65, t.state.w)) * smoothstep(.13, .25, length(t.p));
        solid *= mix(1., visible, worn);
    }
    if solid >= 1. {
        return 15u;
    }
    let i = vec2u(at.xy) & vec2u(3u);
    let bayer = array<u32, 16>(0u, 8u, 2u, 10u, 12u, 4u, 14u, 6u, 3u, 11u, 1u, 9u, 15u, 7u, 13u, 5u);
    let shown = u32(solid * 4. + (f32(bayer[i.y * 4u + i.x]) + .5) / 16.);
    let prefix = array<u32, 5>(0u, 4u, 5u, 13u, 15u);
    return prefix[min(shown, 4u)];
}

@fragment fn mask(t: Body) -> @builtin(sample_mask) u32 {
    return veil(t);
}

fn grain(p: vec3f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3. - 2. * f);
    let lift = vec2f(37., 17.);
    let low = i.xy + lift * i.z;
    let high = low + lift;
    let a = mix(mix(hash(low), hash(low + vec2f(1., 0.)), u.x), mix(hash(low + vec2f(0., 1.)), hash(low + 1.), u.x), u.y);
    let b = mix(mix(hash(high), hash(high + vec2f(1., 0.)), u.x), mix(hash(high + vec2f(0., 1.)), hash(high + 1.), u.x), u.y);
    return mix(a, b, u.z);
}

// Share of a pixel on the positive side of a signed distance.
fn inside(d: f32, w: f32) -> f32 {
    return saturate(d / max(w, 1e-5) + .5);
}

// Coordinates in mm on the sculpted face. The face follows the same surface
// as the beard and goggles, so a profile cannot show a detached eyeball.
fn complexion(m: Material, uv: vec2f, lids: bool, width: f32) -> vec3f {
    let p = vec2f(abs(uv.x), uv.y) * 1000.;
    let x = p.x;
    let y = p.y;
    let aa = max(width * 1000., .48);
    let fine = 1. - smoothstep(2., 9., aa);
    let side = sign(uv.x);
    let cheek = 1. - smoothstep(.08, 1., length((p - vec2f(43., 40.)) / vec2f(28., 23.)));
    let nose = 1. - smoothstep(.15, 1., length((p - vec2f(0., 26.)) / vec2f(20., 17.)));
    let temple = smoothstep(46., 67., x) * (1. - smoothstep(0., 43., abs(y - 72.)));
    var c = mix(m.main, m.second, .64 * cheek + .50 * nose);
    c *= 1. - .16 * temple - .07 * smoothstep(0., 24., -y);
    // A little variation in the cold flush, anchored on the face.
    let fleck = grain(vec3f(uv * 475., 4.7));
    c *= 1. + (.055 + .14 * cheek) * fine * (fleck - .5);

    let speckles = smoothstep(.77, .935, fleck) * (cheek + .25 * nose);
    c *= 1. - .30 * speckles * fine;

    // Planes along the bridge, wing and underside of the nose.
    let wing = (p - vec2f(9.4, 20.4)) / vec2f(6.2, 2.9);
    let shade = 1. - smoothstep(0., 1., length((p - vec2f(0., 17.)) / vec2f(19., 7.)));
    let bridge = length((p - vec2f(14., 46.)) / vec2f(9., 24.));
    c *= 1. - .34 * shade - .13 * (1. - smoothstep(0., 1., bridge));
    let nostril = length(vec2f(wing.x, wing.y - .38 * wing.x + .48 * wing.x * wing.x));
    c *= 1. - fine * .82 * (1. - smoothstep(.1, 1., nostril));
    let groove = length(vec2f(x * .24, (y - 9.) * .105));
    c *= 1. - .11 * (1. - smoothstep(.1, 1., groove));

    // Calm, muted cold-weather lips: thinner profile, soft vermilion border,
    // low saturation so the mouth never reads as painted doll lipstick.
    let u = min(x / 22.5, 1.);
    let full = 1. - u * u;
    let bow = smoothstep(0., 5.5, x) * (1. - smoothstep(5.5, 16., x));
    let lip = y + 7.2 - 1.0 * u * u - .45 * side * u - .45 * bow;
    let shape = min(22.5 - x, min(3.75 * full + lip, (2.75 + 1.05 * bow) * full - lip));
    let tint = mix(m.main, m.second, .52) * vec3f(.86, .74, .76);
    let blush = tint * mix(.82, 1.03, smoothstep(-.6, 1.3, -lip));
    c = mix(c, blush, .56 * inside(shape, aa + 2.8));
    let crease = min(21.8 - x, .38 + .32 * full - abs(lip));
    c = mix(c, tint * .30, .78 * inside(crease, aa + 1.0));
    let corners = 1. - smoothstep(0., 4.2, length(vec2f(x - 21.8, lip + .3)));
    let chin = 1. - smoothstep(0., 1., length(vec2f(x / 17., (lip + 8.5) / 5.)));
    c *= 1. - .22 * corners - .16 * chin;

    if lids && y > 33. && y < 115. {
        let dx = x - 29.5;
        let socket = 1. - smoothstep(.15, 1., length(vec2f(dx / 23., (y - 68.) / 19.)));
        let brow_shadow = 1. - smoothstep(0., 1., length(vec2f(dx / 21., (y - 73.) / 10.)));
        c *= vec3f(1.) - vec3f(.30, .37, .34) * socket - vec3f(.16, .18, .17) * brow_shadow;
        // Defined brow closer over the eye, shading the upper lid.
        let brow = (x - 31.5) / 21.;
        let arch = 79.4 - .65 * brow - 3.1 * brow * brow + 1.2 * smoothstep(-.65, .3, brow) + .65 * side;
        let thick = (3.4 - 1.05 * brow * brow) * (1. - smoothstep(.14, 1.08, brow));
        let hair = min(m.trim * .48, m.main * .28);
        let edge = min(21. - abs(x - 31.5), thick - abs(y - arch)) + .8 * (fleck - .5);
        c = mix(c, hair, inside(edge, aa + 2.3) * (.82 + .16 * fine * fleck));

        // Smaller eyes set back under the brow with a relaxed alpine squint
        // (hooded upper lid, slightly raised lower lid, no wide-open doll stare).
        let blink = 1. - smoothstep(.007, .088, abs(fract(frame.eye.w / 4.15 + .19) - .5) * 4.15);
        let arc = saturate(1. - dx * dx / 138.);
        let outer = y - 65.2 - dx * .055;
        let upper = arc * (2.65 - dx * .045 - (3.45 - dx * .045) * blink) - outer;
        let lower = outer + arc * (2.25 + dx * .032 - (1.55 + dx * .032) * blink);
        let sides = 11.6 - abs(dx);
        let eye = skier.table[1u];
        let clock = frame.eye.w;
        let glance = sin(clock * 1.82) + .57 * sin(clock * 2.51);
        let gaze = smoothstep(.53, .72, glance) - smoothstep(.68, .87, -glance);
        let iris = vec2f(dx + .35 - side * 1.15 * gaze, y - 65.85 + .30 * abs(gaze));
        let r = length(iris);
        let ring = smoothstep(3.55, 4.85, r);
        var colour = mix(eye.second, eye.trim, ring);
        colour *= 1. - .50 * smoothstep(-2.5, 3.2, iris.y);
        colour = mix(colour, eye.trim, inside(2.25 - r, aa));
        let white = mix(eye.main * .56, m.second * .42, .68 * smoothstep(5.5, 11.8, abs(dx)));
        colour = mix(white, colour, inside(4.85 - r, aa));
        // Strong upper-lid shadow across sclera and iris prevents glowing whites.
        colour *= .34 + .66 * smoothstep(.15, 3.6, upper);
        let light = length(iris - vec2f(side * 1.55, 1.05));
        colour += vec3f(.48, .56, .64) * fine * inside(.62 - light, aa);
        c = mix(c, colour, inside(min(sides, min(upper, lower)), aa));
        let lash = min(sides + .8, .88 + .022 * dx - abs(upper + .30));
        c = mix(c, hair * .40, inside(lash, aa + .6));
        let fold = min(sides, .66 - abs(upper + 1.8 + 1.9 * arc));
        c *= 1. - .28 * inside(fold, aa + 1.8) * fine;
        let rim = min(sides, .75 - abs(lower + .25));
        c = mix(c, m.second * .52, inside(rim, aa + 1.3) * .50);
        let under = min(sides, 2.2 - abs(lower + 3.0 + 1.7 * arc));
        c *= 1. - .15 * inside(under, aa + 2.8);
    }
    return c;
}

// The skin of a face. `uv` is metres across from the middle and up from a height
// under the chin, so that lips and brows are drawn finer than the triangles.
// `edge`: how much of a woman, what faces forward, metres from the lashes, and
// how much blood the cold has brought up.
fn hill(x: f32) -> f32 {
    return pow(max(1. - x * x, 0.), 2.);
}

fn visage(m: Material, uv: vec2f, edge: vec4f, w: f32, away: f32) -> vec3f {
    let fine = 1. - smoothstep(1.5, 5., away);
    let woman = saturate(edge.x * 5.);
    let front = smoothstep(.02, .10, edge.y);
    let x = abs(uv.x);
    let fleck = grain(vec3f(uv * 420., 4.7));
    let mottle = grain(vec3f(uv * 95., 1.3));
    var c = m.main * vec3f(.97, .95, .94);
    let blood = saturate(edge.w * (.70 + .55 * mottle));
    c = mix(c, m.second * vec3f(1.02, 1.05, 1.05), .55 * blood);
    c *= 1. + fine * (.10 * (fleck - .5) + .08 * (mottle - .5));
    // Shaved, but not this morning.
    let beard = (1. - woman) * front * smoothstep(.092, .078, uv.y + .25 * (x - .02)) * smoothstep(-.005, .012, uv.y);
    c = mix(c, c * vec3f(.80, .80, .84), beard * .55);
    // Muted lips without a drawn outline, darkest where they meet.
    let line = uv.y - (.0643 + .0010 * hill(x / .008) - .0006 * (x / .02) * (x / .02));
    let bow = .0068 - .0016 * hill(x / .0035) - .0050 * (x / .0240) * (x / .0240);
    let under = .0084 - .0080 * (x / .0215) * (x / .0215);
    let lip = front * smoothstep(-.0016, .0020, min(bow - line, line + under));
    c = mix(c, m.main * mix(vec3f(.72, .47, .43), vec3f(.68, .38, .36), woman), .68 * lip);
    c *= 1. - .55 * front * hill(line / (.0011 + w)) * smoothstep(.0245, .0200, x);
    // Dark nostrils, and shade in the crease beside the nose.
    let hole = length((vec2f(x, uv.y) - vec2f(.0062, .0842)) / vec2f(.0046, .0030));
    c *= 1. - .80 * front * smoothstep(1.25, .55, hole);
    let wing = length((vec2f(x, uv.y) - vec2f(.0182, .0905)) / vec2f(.0030, .0085));
    c *= 1. - .16 * front * smoothstep(1.4, .4, wing);
    // Brows are hairs over skin, thinner to the outside.
    let along = (x - .0125) / .0385;
    let arch = .1402 + .0066 * sin(min(max(along, 0.) * 2.2, 1.55)) - .0045 * smoothstep(.62, 1., along) + .0014 * woman;
    let thick = mix(.0047, .0034, woman) * mix(1., .42, saturate(along)) * smoothstep(-.06, .08, along);
    let strand = noise(vec2f(x * 900. + uv.y * 700., uv.y * 420. - x * 260.));
    let brow = front * smoothstep(1.02, .88, along) * smoothstep(-.08, .02, along) * smoothstep(-.0010, .0020, thick - abs(uv.y - arch) + .0018 * (strand - .5) * fine);
    let hair = mix(m.trim, m.main * .30, .25);
    c = mix(c, hair, .74 * brow * mix(1., .78 + .3 * strand, fine));
    // Lashes thicken the edge of the upper lid.
    let lash = 1. - smoothstep(.0002, .0017 + w, abs(edge.z));
    return mix(c, hair * .35, .88 * lash);
}

// An eyeball, `at` in metres from its axis. Both look at the same point.
fn eyeball(m: Material, at: vec2f, side: f32, w: f32) -> vec3f {
    let clock = frame.eye.w;
    let glance = sin(clock * .61) + .57 * sin(clock * .97);
    let gaze = vec2f(.0012 * (smoothstep(.6, .8, glance) - smoothstep(.6, .8, -glance)) - side * .0004, -.0002);
    let q = at - gaze;
    let r = length(q);
    let rays = noise(vec2f(atan2(q.y, q.x) * 9., r * 700.));
    var iris = m.second * (.65 + .75 * rays) * (1. + .5 * smoothstep(.002, -.004, q.y));
    iris = mix(iris, m.trim, smoothstep(.0044, .0058, r) * .85);
    iris = mix(iris, m.trim, inside(.0022 - r, w));
    let white = mix(m.main, m.main * vec3f(.88, .60, .55), smoothstep(.007, .0115, abs(at.x)));
    return mix(white, iris, smoothstep(.0004 + w, -.0004 - w, r - .0057));
}

// Drawings on a ski: distance into the second and the third colour. `at.x` goes
// across, positive on the outside of the pair, `at.y` along from the boot;
// `ends` are tail and tip.
fn topsheet(design: u32, at: vec2f, ends: vec2f) -> vec2f {
    let s = at.y;
    switch design {
        case 0u: {
            let d = s + .9 * at.x;
            let bands = max(.13 - abs(d - .52), .09 - abs(d + .46));
            return vec2f(bands, max(.012 - abs(d - .355), .012 - abs(d + .335)));
        }
        case 1u: {
            let d = s + 1.3 * abs(at.x);
            let front = max(.020 - abs(d - .38), .030 - abs(d - .47));
            let back = max(.020 - abs(d + .38), .030 - abs(d + .47));
            return vec2f(max(front, d - .56), max(back, -.56 - d));
        }
        case 2u: {
            return vec2f(at.x, .003 - abs(at.x));
        }
        case 3u: {
            let start = min(s - ends.x - .10, ends.y - .16 - s) * .3;
            let thin = max(.0032 - abs(at.x - .007), .0032 - abs(at.x - .019));
            return vec2f(min(.0085 - abs(at.x + .017), start), min(thin, start));
        }
        default: {
            let d = max(s - ends.y + .30, ends.x + .20 - s) + .8 * at.x * sign(s);
            return vec2f(d, .008 - abs(d + .026));
        }
    }
}

// Colours of a piece. `at` is metres around and along it, `bind` its place on
// the standing skier, `w` the width of a pixel and `line` that of its edges, m.
fn painted_cloth(m: Material, bind: vec3f, at: vec2f, edge: vec2f, w: f32, line: vec2f) -> vec3f {
    let kind = u32(m.pattern + .5);
    let size = abs(m.span.z);
    let q = at / size;
    let soft = w / size;
    var c = m.main;
    var two = 0.;
    var three = 0.;
    switch kind {
        case 1u: {
            // Blocks that meet at a slant, thin trim between them.
            let d = q.y + .42 * q.x;
            let k = abs(fract(d / .30) - .5) * .30;
            two = inside(k - .078, soft);
            three = inside(.0055 - abs(k - .078), soft);
        }
        case 2u: {
            let k = abs(fract(q.y / .078) - .5) * .078;
            two = inside(k - .0225, soft);
            three = inside(.0035 - k, soft);
        }
        case 3u: {
            let s = bind / size;
            let a = grain(s * vec3f(9., 13., 9.)) + .42 * grain(s * 27. + 5.);
            let b = grain(s * vec3f(10., 15., 10.) + 31.) + .42 * grain(s * 29.);
            let f = 24. * soft;
            two = saturate((a - .76) / max(f, .012) + .5);
            three = saturate((b - .90) / max(f, .012) + .5);
        }
        case 4u: {
            let along = select(bind.y, at.y, m.span.z < 0.);
            let t = saturate((along - m.span.x) / max(m.span.y - m.span.x, .01));
            // Rasterised, like a print.
            let dots = (hash(floor(at * 420.)) - .5) * .10 * saturate(.0024 / max(w, 1e-5));
            two = smoothstep(.72, .12, t + dots);
        }
        case 5u: {
            let k = abs(fract(q / vec2f(.066, .070)) - .5) * .07;
            let weft = inside(k.y - .0215, soft);
            let warp = inside(k.x - .0215, soft);
            two = .5 * (weft + warp);
            three = .75 * max(inside(.0018 - abs(k.y - .008), soft), inside(.0018 - abs(k.x - .008), soft));
        }
        case 6u: {
            // Three ranges, one behind the other, snow on the first.
            let row = floor(q.y / .155);
            let y = q.y - row * .155;
            let x = q.x + row * .071;
            let ridge = .036 + .052 * abs(fract(x / .113) - .5) * 2. + .024 * abs(fract(x / .047 + .3) - .5) * 2.;
            two = inside(ridge - y, soft);
            three = inside(.017 + .010 * abs(fract(x / .021) - .5) * 2. - abs(ridge - y - .008), soft) * two;
        }
        case 7u: {
            // Eight-pointed stars, as knitted.
            let cell = vec2f(.074, .074);
            let row = floor(q.y / cell.y);
            let g = (fract(vec2f(q.x / cell.x + .5 * (row - 2. * floor(row * .5)), q.y / cell.y)) - .5) * cell;
            let stitch = .0042;
            let s = select(g, (floor(g / stitch) + .5) * stitch, soft < stitch * .5);
            let a = abs(s);
            let cross = max(a.x, a.y) < .0235 && min(a.x, a.y) < .0024;
            let slant = abs(a.x - a.y) < .0030 && max(a.x, a.y) < .0170;
            two = select(0., 1., cross || slant) * saturate(1.6 - soft * 160.);
            three = inside(.0028 - abs(abs(g.y) - .0345), soft);
        }
        default: {}
    }
    c = mix(c, m.second, two);
    c = mix(c, m.trim, three);
    c = mix(c, m.second, inside(edge.x, line.x));
    if m.span.z < 0. {
        let lines = topsheet(u32(max(m.span.w, 0.) + .5), at, m.span.xy);
        c = mix(c, m.second, inside(lines.x, w));
        return mix(c, m.trim, inside(lines.y, w));
    }
    let trim = select(edge.y, m.span.w - abs(edge.y), m.span.w >= 0.);
    return mix(c, m.trim, inside(trim, line.y));
}

// Height of the small folds and of the weave, m. Macro textile structure
// (wool wales, sherpa fleece tufts, baffle seams and ripstop crinkles) stays
// readable past 3 m. Wind flutter belongs to the `cloth` pass, not here.
fn relief(m: Material, weave: u32, at: vec2f, edge: vec4f, squeeze: f32, fine: f32, macro_w: f32) -> f32 {
    var h = 0.;
    if m.folds > 0. {
        let q = vec2f(at.x * 8.5 + at.y * 2.5, at.y * 20. + at.x * 6.);
        let warp = noise(q * .5 + 3.);
        let a = 1. - abs(2. * noise(q + warp * 2.0) - 1.);
        let b = 1. - abs(2. * noise(q * vec2f(1.7, 2.0) + 11. - warp * 1.5) - 1.);
        h += m.folds * (saturate(edge.w) * .72 + squeeze * 1.2) * (a * a * .72 + .38 * b);
    }
    if weave == LOCKS {
        // Clumps, and the strands in them.
        h += .0021 * noise(vec2f(at.x * 170., at.y * 12.)) + .0008 * noise(vec2f(at.x * 460. + 7., at.y * 19.));
    }
    let seam = abs(edge.z);
    if weave == NYLON || weave == SHELL {
        // Stitching pulls the cloth in and puckers it; deeper on quilted down baffles.
        let near = exp(-seam * select(120., 62., weave == NYLON));
        let pucker = noise(vec2f(at.x * 88., at.y * 88.));
        h += near * (select(.0008, .0016, weave == NYLON) * pucker - select(.0014, .0024, weave == NYLON));
        if weave == NYLON {
            // Small ripstop wrinkles across down baffles break up shoulder highlights.
            let wq = vec2f(at.x * 24., at.y * 52.) + noise(at * 8.5) * 1.7;
            let crinkle = 1. - abs(2. * noise(wq) - 1.);
            h += .0020 * (.38 + .62 * saturate(edge.w)) * (crinkle - .5) * macro_w;
        }
    }
    if macro_w > 0. {
        if weave == KNIT {
            // Chunky alpine rib-knit wales readable at 3 m, fine purl stitches up close.
            let rib = abs(fract(at.x / .0115) - .5) * 2.;
            let purl = abs(fract(at.y / .0075 + rib * .5) - .5) * 2.;
            h += macro_w * .0017 * rib + fine * .0006 * purl;
        } else if weave == FLEECE {
            // High-loft clumped sherpa tufts at 3 m plus fine pile close up.
            h += macro_w * .0026 * (noise(at * 92.) - .5) + fine * .0018 * (noise(at * 340.) + .45 * noise(at * 700.));
        }
    }
    if fine > 0. {
        if weave == LEATHER {
            h += fine * .00035 * noise(at * 580.);
        } else if weave == SKIN {
            // Subtle skin micro-grain prevents waxy PVC specular uniformity close up.
            h += fine * .00014 * (noise(at * 780.) - .5);
        }
    }
    return h;
}

// Realtime GGX-prefiltered alpine cubemap reflection, augmented with subtle
// local pine silhouettes when skiing inside dense forest.
fn around(d: vec3f, rough: f32) -> vec3f {
    var env = envReflect(d, rough);
    let forest = terrainMap(vec3f(0.)).y * (1. - bareLand());
    if forest > .05 && rough < .35 {
        let lon = atan2(d.x, d.z);
        let crown = .03 + .11 * forest * (.55 + .45 * noise(vec2f(lon * 19., 4.)));
        let pineCol = vec3f(.025, .07, .065) * (frame.ambient.rgb * 1.4 + frame.direct.rgb * .22);
        let mask = (1. - smoothstep(crown - .02 - rough * .18, crown + .02 + rough * .18, d.y)) * saturate(forest * 1.4) * (1. - rough * 2.5);
        env = mix(env, pineCol, saturate(mask));
    }
    return env;
}

// Snow on the skier, matching the snow underfoot: crisp sunlit snow albedo,
// realtime alpine diffuse IBL, backlit icy-blue subsurface rim, and delicate crystal glint.
fn clinging(n: vec3f, v: vec3f, s: vec3f, lit: f32, open: f32, thick: f32) -> vec3f {
    let sun = frame.sun.xyz;
    let ndl = dot(n, sun);
    let direct = frame.direct.rgb * sunOn(ndl) * lit;
    let ibl = envDiffuse(n) * .68;
    let sky = mix(frame.ambient.rgb * max(skyOn(n), .12) + vec3f(.16, .20, .25) * (.82 - .32 * n.y) * daylight(), ibl, .48);
    // Soft backlit icy-cyan subsurface glow through thin powder edges on shoulders & knees.
    let sss = vec3f(.48, .82, 1.0) * pow(saturate(dot(v, -sun)), 2.5) * (.08 + .16 * lit) * (1. - .45 * thick) * daylight();
    // Crisp micro-crystal snow glint in direct sunlight.
    let h = normalize(sun + v);
    let sparkCell = grain(s * 340. + floor(v * 2.5) * .35);
    let glint = smoothstep(.88, .99, sparkCell) * pow(saturate(dot(n, h)), 28.) * lit * frame.direct.w * 1.4;
    let base = vec3f(.89, .955, 1.0) * (direct + sky * open) * mix(.84, 1.03, thick);
    return base + sss + frame.direct.rgb * glint;
}

// The alpha stays 0: the camera travels with the skier, and the last pass blurs
// only what has alpha.
struct Shade {
    @location(0) color: vec4f,
    @builtin(sample_mask) samples: u32
}

@fragment fn worn(t: Body) -> Shade {
    let m = skier.table[t.slot];
    let weave = u32(m.weave + .5);
    let away = length(t.p);
    let v = -t.p / away;
    let dx = dpdx(t.p);
    let dy = dpdy(t.p);
    // Width of a pixel on the cloth, m.
    let pixel = length(fwidth(t.p));
    // Never far from its width in the world: at a crown the coordinates run
    // together, and where two pieces meet they jump.
    let w = clamp(length(fwidth(t.cloth)) * .7, 1e-5, 2. * pixel);
    let line = clamp(fwidth(t.edge), vec4f(1e-5), vec4f(1.5 * pixel));
    let flat_n = normalize(t.n);
    var n = flat_n;
    let open = saturate(t.state.x);

    // Folds, puckers and stitches, from differences on the surface.
    let cloudy = weave != HAIR && weave < MIRROR && (m.folds > 0. || weave != 0u) || weave == LOCKS;
    let detail = cloudy && away < 26.;
    let ax = dpdx(t.cloth);
    let ay = dpdy(t.cloth);
    let ex = dpdx(t.edge);
    let ey = dpdy(t.edge);
    var hollow = 1.;
    if detail {
        let fine = saturate(1.6 - w * 420.);
        let macro_w = saturate(1.95 - w * 220.);
        let h = relief(m, weave, t.cloth, t.edge, t.state.z, fine, macro_w);
        let hx = relief(m, weave, t.cloth + ax, t.edge + ex, t.state.z, fine, macro_w) - h + rippled(t.wave, dpdx(t.wave));
        let hy = relief(m, weave, t.cloth + ay, t.edge + ey, t.state.z, fine, macro_w) - h + rippled(t.wave, dpdy(t.wave));
        let r1 = cross(dy, flat_n);
        let r2 = cross(flat_n, dx);
        let det = dot(dx, r1);
        let slope = (r1 * hx + r2 * hy) * sign(det) / max(abs(det), 1e-12);
        let steep = length(slope);
        // At a seam between pieces the coordinates jump.
        let sane = select(0., min(1., .68 / max(steep, 1e-4)), steep < 6.);
        n = normalize(flat_n - slope * sane);
        if m.folds > 0. {
            hollow = mix(1., .86 + .25 * saturate(h / (m.folds * 1.45)), saturate(t.edge.w + t.state.z));
        }
    }

    var dye = m.main;
    if weave == SKIN {
        // Feather the face into the temples and the sides of the jaw.
        let face = smoothstep(-.034, .036, t.edge.x) * (1. - smoothstep(20., 26., away));
        if face > 0. {
            dye = mix(dye, complexion(m, t.cloth, t.edge.y > 0., w), face);
        }
        dye *= .86;
    } else if weave == VISAGE {
        dye = visage(m, t.cloth, t.edge, w, away);
    } else if weave == EYE {
        dye = eyeball(m, t.cloth, sign(t.bind.x), w);
    } else {
        dye = painted_cloth(m, t.bind, t.cloth, t.edge.xy, w, max(line.xy, vec2f(.35 * pixel)));
    }
    var gloss = saturate(m.gloss);
    let seam = abs(t.edge.z);
    if m.seam > 0. {
        // A dark join with a row of stitches beside it. The new people tell the
        // sides apart, and have the row on one of them.
        let join = inside(m.seam * .5 - seam, line.z) * saturate(1.6 - w * 260.);
        dye *= 1. - .62 * join;
        if weave == SHELL || weave == NYLON || weave == LEATHER {
            let run = abs(fract((t.cloth.x + t.cloth.y) / .0085) - .5) * 2.;
            let row = step(0., t.edge.z);
            let stitch = row * inside(.0006 - abs(seam - .0042), line.z) * step(.35, run) * saturate(1.4 - w * 700.);
            dye = mix(dye, dye * .62 + .12, stitch);
        }
    }
    if weave == LOCKS {
        // Dark between the clumps, bleached at the ends of some.
        let clump = noise(vec2f(t.cloth.x * 170., t.cloth.y * 12.));
        let strand = noise(vec2f(t.cloth.x * 1100., t.cloth.y * 24.));
        let near = saturate(1.5 - w * 400.);
        dye = mix(dye, m.second, .55 * smoothstep(.45, .95, clump));
        dye *= mix(1., .52 + .75 * smoothstep(.1, .75, clump), saturate(1.5 - w * 120.));
        dye *= .80 + .40 * mix(.5, strand, near);
    }
    if weave == HAIR {
        let strand = noise(vec2f(t.cloth.x * 900., t.cloth.y * 26.));
        let root_dark = mix(.66, 1., smoothstep(0., .14, t.cloth.y));
        let luma = dot(dye, vec3f(.299, .587, .114));
        dye = mix(vec3f(luma), dye, .76) * root_dark;
        dye *= .76 + .46 * mix(.5, strand, saturate(1.5 - w * 500.));
    }

    // Snow settles softly on true upward ledges (shoulders, hood, hat crown),
    // gathers inside actual cloth fold hollows and seams, and dusts lower hems,
    // staying thin and translucent at the rim and sparse on vertical cloth.
    let lowHem = smoothstep(.30, .10, t.bind.y);
    let cloth = weave == SHELL || weave == NYLON || weave == KNIT || weave == FLEECE;
    let affinity = mix(t.state.y, sqrt(t.state.y), select(.0, .48, cloth));
    let load = max(t.state.y * skier.origin.w * (.16 + .88 * lowHem), affinity * skier.state.z);
    var snow = 0.;
    var thick = 0.;
    var snowBlend = 0.;
    var gran = vec3f(0.);
    if load > .004 {
        let s = t.bind;
        let softC = grain(s * 16. + vec3f(1.3, .7, 4.1));
        let medC = grain(s * 38. + vec3f(softC * 1.4, .0, 5.3));
        let fineC = grain(s * 105. + vec3f(medC * 1.1, 3.7, 1.9));
        let crystal = .42 * softC + .36 * medC + .22 * fineC;
        let seamTrap = select(0., exp(-seam * 145.) * .42, m.seam > 0.);
        let foldHollow = saturate((1. - hollow) * 3.2 + t.state.z * .75) * .56;
        let upShelf = smoothstep(.42, .88, t.ledge) * .64;
        let vertShed = mix(.26, 1., smoothstep(.18, .68, max(t.ledge, lowHem)));
        let lie = (upShelf + lowHem * .66 + seamTrap + foldHollow) * mix(vertShed, 1., saturate(foldHollow + seamTrap));
        let want = saturate(load * lie * 1.25);
        let thresh = .74 - .54 * want;
        let raw = smoothstep(thresh, thresh + .46, crystal) * smoothstep(.04, .32, want);
        let rimSoft = pow(raw, 1.45) * mix(.44, .82, raw);
        let frost = .30 * smoothstep(.03, .38, want) * smoothstep(.46, .88, .55 * medC + .45 * fineC)
            * saturate(upShelf + seamTrap * 1.3 + foldHollow * 1.2 + lowHem * .75);
        snow = saturate(max(rimSoft, frost));
        thick = smoothstep(thresh + .10, thresh + .46, crystal) * rimSoft;
        snowBlend = saturate(rimSoft * .55 + frost * .25);
        gran = (vec3f(grain(s * 140.), grain(s * 140. + 11.), grain(s * 140. + 23.)) - .5) * .20;
    }
    // Soft powder surface grain without a hard paint-lip bevel.
    let tx = dpdx(thick);
    let ty = dpdy(thick);
    var snowN = n;
    if snowBlend > .001 {
        let r1 = cross(dy, flat_n);
        let r2 = cross(flat_n, dx);
        let det = dot(dx, r1);
        let snowSlope = (r1 * tx + r2 * ty) * sign(det) / max(abs(det), 1e-12);
        let clampedSlope = snowSlope * min(1., 1.4 / max(length(snowSlope), 1e-4)) * .0035;
        snowN = normalize(mix(n, normalize(flat_n - clampedSlope + gran * (.30 + .55 * thick)), snowBlend));
    }
    // Only fresh snow is as white as that: white plastic keeps its shape.
    let bright = max(dye.x, max(dye.y, dye.z));
    dye *= 1. - .24 * bright * bright * bright;
    gloss *= 1. - snow;

    let sun = frame.sun.xyz;
    let lit = sunlight(t.p, flat_n);
    let ndv = saturate(dot(n, v));
    let ndl = dot(n, sun);
    let storm = frame.sun.w;
    let shut = open * hollow;
    let svf = terrainSky(t.p);
    let lampLight = warmLamps(t.p, n, gloss);
    // Realtime diffuse IBL blends true sky radiance and snow bounce underneath the skier.
    let sky = mix(vec3f(.23, .31, .50), frame.ambient.rgb, max(storm, frame.head.w)) * svf * (.50 + .50 * (n.y * .5 + .5));
    let bounce = vec3f(.72, .83, .98) * (.5 - .5 * n.y) * (.26 + .34 * lit * svf) * (1. - storm * .5) * daylight();
    let iblFill = envDiffuse(n) * svf * .68;
    let fill = mix(sky + bounce, iblFill, .45) * shut;
    let half = normalize(sun + v);
    let ndh = saturate(dot(n, half));

    if weave == MIRROR {
        // Lens: the world in the colour of its coating, dark behind it.
        let r = reflect(-v, n);
        let glass = .30 + .70 * pow(1. - ndv, 3.);
        // The coating turns toward its complement at a slant.
        let coat = mix(m.main, m.second + vec3f(.10, .02, .16), .55 * pow(1. - ndv, 1.5));
        var seen = around(r, 0.) * mix(coat * 1.5 + .04, vec3f(1.), pow(1. - ndv, 5.));
        let glare = pow(saturate(dot(r, sun)), 900.) * 14. + pow(saturate(dot(r, sun)), 60.) * .55;
        seen += frame.direct.rgb * glare * lit * mix(vec3f(1.), coat, .3) + lampLight * .85;
        var c = m.main * .10 * (fill + frame.direct.rgb * saturate(ndl) * lit + lampLight) + seen * glass * (.55 + .45 * open) * 1.45;
        c = mix(c, clinging(snowN, v, t.bind, lit, open * svf, thick) + vec3f(.88, .94, 1.) * lampLight * .6, snow);
        return Shade(vec4f(air(t.p, c), 0.), veil(t));
    }

    // Pile and folds let a little sun around the edge; technical shell stays crisp.
    var wrap = .08;
    if weave == SKIN || weave == VISAGE || weave == FLEECE {
        wrap = .34;
    } else if weave == KNIT {
        wrap = .26;
    } else if weave == NYLON {
        wrap = .16;
    }
    let key = frame.direct.rgb * 1.2 * saturate((ndl + wrap) / (1. + wrap)) * lit * mix(1., hollow, .55);
    var c = dye * (fill + key + lampLight);
    if weave == SKIN || weave == VISAGE {
        // Blood under the skin warms the edge of the shadow.
        c += dye * vec3f(.30, .06, .025) * frame.direct.rgb * lit * saturate(.45 - abs(ndl - .05));
    }
    // Roughness-attenuated Fresnel prevents bright white grazing hotspots on
    // cloth and matte gear in low sun; nylon ripstop gets a broad, weak satin
    // highlight broken up by baffles and micro-wrinkles, never cubemap glare.
    let metal = m.metal;
    let tight = exp2(2. + 8.5 * gloss);
    let tint = mix(vec3f(.038), dye, metal);
    let max_f = mix(tint + (1. - tint) * gloss * gloss * .38, vec3f(1.), metal);
    let fresnel = tint + (max_f - tint) * pow(1. - saturate(dot(half, v)), 5.);
    let norm = mix(.052, .105, gloss);
    var spark = pow(ndh, tight) * (tight + 2.) * norm * saturate(ndl) * lit * mix(.65, 1., hollow);
    if weave == NYLON {
        spark = (pow(ndh, 5.5) * .62 + pow(ndh, 18.) * .18) * saturate(ndl) * lit * mix(.50, 1., hollow);
    }
    if metal > .25 {
        let along = normalize(cross(cross(vec3f(0., 1., 0.), n) + vec3f(1e-3), n));
        let aniso = sqrt(max(0., 1. - pow(dot(along, half), 2.)));
        let brushed = (.72 * pow(aniso, mix(14., 42., gloss)) + .28 * pow(ndh, tight * .5)) * (5. + 15. * gloss) * .11 * saturate(ndl + .1) * lit;
        spark = mix(spark, brushed, metal);
    }
    if weave == HAIR || weave == LOCKS {
        // Muted natural keratin highlight band across strands without saturating yellow.
        let along = normalize(cross(cross(vec3f(0., 1., 0.), n) + vec3f(1e-3), n));
        let s = sqrt(max(0., 1. - pow(dot(along, half), 2.)));
        spark = (.34 * pow(s, 32.) + .16 * pow(s, 8.)) * saturate(ndl + .25) * lit * m.gloss * 1.3;
        c += frame.direct.rgb * spark * mix(vec3f(.32), dye * 1.15, .40);
    } else {
        c += min(frame.direct.rgb * fresnel * spark, vec3f(5.));
        let hard_surface = weave == 0u || metal > .25;
        let smooth_ = select(0., smoothstep(.36, .86, gloss) * mix(.42, 1., metal), hard_surface);
        if smooth_ > 0. {
            let r = reflect(-v, n);
            let edge = tint + (max_f - tint) * pow(1. - ndv, 5.) * .75;
            let rough = mix(1. - gloss, max(.20, .68 * (1. - gloss)), metal);
            c = c * (1. - metal * .85) + (around(r, rough) + lampLight * .40) * edge * smooth_ * shut;
        }
    }
    // Restrained grazing pile sheen on wool and fleece without glowing rims.
    let fuzz_exp = select(3.2, 2.4, weave == KNIT || weave == FLEECE);
    let fuzz = m.sheen * pow(1. - ndv, fuzz_exp);
    c += mix(dye, vec3f(.58, .72, .94), .32) * fuzz * (fill + .30 * frame.direct.rgb * lit * saturate(ndl + .4) + .25 * lampLight);
    c = mix(c, clinging(snowN, v, t.bind, lit, open * svf, thick) + vec3f(.88, .94, 1.) * lampLight * .6, snow);
    return Shade(vec4f(air(t.p, c), 0.), veil(t));
}
