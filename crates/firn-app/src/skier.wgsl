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
    // Opacity, airspeed, snow from a fall, wearer of the camera.
    state: vec4f,
    visibility: vec4f,
    bones: array<array<vec4f, 2>, 96>,
    table: array<Material, 31>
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
    @location(8) @interpolate(flat) visible: f32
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
    let p = skier.origin.xyz + turned(real, pos) + moved;
    // Cloth between two bones that have turned against each other crumples.
    let squeeze = saturate(16. * wt.x * wt.y * (1. - abs(near)));
    return Body(onScreen(p), p, turned(real, n.xyz), pos, cloth, edge * vec4f(.25, .25, .25, 1.),
        vec4f(n.w, f32(slot.y) / 255., squeeze, f32(slot.z)), slot.x, n.y, skier.visibility[slot.w]);
}

// Fades by leaving out samples, so that nothing has to be sorted.
fn veil(t: Body) -> u32 {
    let at = t.pos;
    var solid = skier.state.x * t.visible;
    let worn = frame.look.x * skier.state.w;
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
    let cheek = 1. - smoothstep(.08, 1., length((p - vec2f(43., 36.)) / vec2f(28., 24.)));
    let nose = 1. - smoothstep(.15, 1., length((p - vec2f(0., 26.)) / vec2f(19., 17.)));
    var c = mix(m.main, m.second, .34 * cheek + .23 * nose);

    // Under the nose, the nostril turns outwards into the wing.
    let wing = (p - vec2f(9., 20.)) / vec2f(6., 2.7);
    let shade = 1. - smoothstep(0., 1., length((p - vec2f(0., 17.)) / vec2f(16., 6.)));
    c *= 1. - .29 * shade;
    let nostril = length(vec2f(wing.x, wing.y - .45 * wing.x));
    c *= 1. - fine * .66 * (1. - smoothstep(.1, 1., nostril));

    // Slightly lifted corners and a soft highlight under the lip.
    let u = min(x / 24., 1.);
    let smile = -6. + 5.0 * u * u - .8 * smoothstep(0., 6., x) * (1. - u);
    let lip = y - smile;
    let full = 1. - u * u;
    let shape = min(24. - x, min(4.7 * full + lip, (3. + 1.3 * sin(u * 6.)) * full - lip));
    let blush = m.second * mix(.60, .96, smoothstep(-1., 1., -lip));
    c = mix(c, blush, inside(shape, aa + 1.6));
    let crease = min(24.5 - x, 1.05 + .35 * full - abs(lip));
    c = mix(c, m.second * .16, inside(crease, aa + .55));
    let dimple = 1. - smoothstep(0., 4., length(p - vec2f(23., -1.5)));
    c *= 1. - .35 * dimple - .10 * (1. - smoothstep(0., 6., abs(y + 15.))) * full;

    if lids && y > 33. && y < 115. {
        let dx = x - 31.;
        let socket = 1. - smoothstep(.2, 1., length(vec2f(dx / 25., (y - 69.) / 23.)));
        c *= 1. - .25 * socket;
        // The brow rises and tapers towards the temple.
        let brow = (x - 32.) / 21.;
        let arch = 87. + 3.8 * brow - 5.2 * brow * brow;
        let thick = 3.6 - 1.55 * brow * brow - .86 * brow;
        let hair = min(m.trim * .56, m.main * .32);
        let edge = min(20.5 - abs(x - 32.), thick - abs(y - arch));
        c = mix(c, hair, inside(edge, aa + 1.1));

        // Both lids meet on a blink. The upper lid casts a shadow over
        // the iris. The small reflection sits on the same side of both eyes.
        let blink = 1. - smoothstep(.009, .075, abs(fract(frame.eye.w / 4.15 + .19) - .5) * 4.15);
        let arc = saturate(1. - dx * dx / 222.);
        let outer = y - 65. - dx * .082;
        let upper = arc * (5.9 - 7. * blink) - outer;
        let lower = outer + arc * (4.25 - 3.2 * blink);
        let sides = 15. - abs(dx);
        let eye = skier.table[1u];
        let iris = vec2f(dx + .55, y - 65.7);
        let r = length(iris);
        let ring = smoothstep(4.35, 6.0, r);
        var colour = mix(eye.second, eye.trim, ring);
        colour *= 1. - .45 * smoothstep(-3., 4., iris.y);
        colour = mix(colour, eye.trim, inside(3.25 - r, aa));
        colour = mix(eye.main, colour, inside(6.25 - r, aa));
        colour *= .52 + .48 * smoothstep(0., 5., upper);
        let light = length(iris - vec2f(sign(uv.x) * 2.1, 2.45));
        colour += vec3f(.92, .96, 1.) * fine * inside(1.18 - light, aa);
        c = mix(c, colour, inside(min(sides, min(upper, lower)), aa));
        let lash = min(sides + 1., 1.1 + .026 * dx - abs(upper + .43));
        c = mix(c, hair * .42, inside(lash, aa + .45));
        let fold = min(sides, .74 - abs(upper + 5.4));
        c *= 1. - .24 * inside(fold, aa + 1.6) * fine;
        c *= 1. - .26 * inside(min(sides, .9 - abs(lower)), aa + .7);
    }
    return c;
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

// Height of the small folds and of the weave, m.
fn relief(m: Material, weave: u32, at: vec2f, edge: vec4f, squeeze: f32, fine: f32) -> f32 {
    var h = 0.;
    if m.folds > 0. {
        // Long around the limb, short along it, broken up, with ridges
        // sharper than the hollows between them.
        let q = vec2f(at.x * 9. + at.y * 3., at.y * 21. + at.x * 7.);
        let warp = noise(q * .5 + 3.);
        let a = 1. - abs(2. * noise(q + warp * 2.1) - 1.);
        let b = 1. - abs(2. * noise(q * vec2f(1.8, 2.1) + 11. - warp * 1.6) - 1.);
        h += m.folds * (saturate(edge.w) * .7 + squeeze * 1.2) * (a * a * .7 + .4 * b);
    }
    let seam = abs(edge.z);
    if weave == NYLON || weave == SHELL {
        // Stitching pulls the cloth in and puckers it.
        let near = exp(-seam * select(130., 75., weave == NYLON));
        let pucker = noise(vec2f(at.x * 95., at.y * 95.));
        h += near * (select(.0007, .0012, weave == NYLON) * pucker - .0014);
        // High-speed airflow sets loose shell panels into travelling micro-ripples.
        let flutter = saturate((skier.state.y - 5.) / 24.) * (.28 + .72 * saturate(edge.w));
        if flutter > 0. {
            let phase = frame.eye.w * (18. + .55 * skier.state.y) - at.y * 28. + noise(at * 13.) * 4.5;
            h += .0016 * flutter * sin(phase);
        }
    }
    if fine > 0. {
        if weave == KNIT {
            // Ribs of little chevrons.
            let rib = abs(fract(at.x / .0078) - .5) * 2.;
            let purl = abs(fract(at.y / .0062 + rib * .5) - .5) * 2.;
            h += fine * (.0011 * rib + .0005 * purl);
        } else if weave == FLEECE {
            h += fine * .0022 * (noise(at * 330.) + .5 * noise(at * 710.));
        } else if weave == LEATHER {
            h += fine * .0003 * noise(at * 620.);
        }
    }
    return h;
}

// What a shiny thing on a snowy mountain mirrors: sky, sun, treeline, far ridges and snow.
fn around(d: vec3f, rough: f32) -> vec3f {
    let up = d.y;
    let lon = atan2(d.x, d.z);
    let mu = saturate(dot(d, frame.sun.xyz));
    let u = 31. * sqrt(saturate(up));
    let idx = min(30u, u32(u));
    let lut = mix(frame.sky[idx].xyz, frame.sky[idx + 1u].xyz, u - f32(idx)) * vec3f(.36, .81, 2.6);
    let haze = exp(-max(up, 0.) * 11.);
    let clearSky = mix(mix(vec3f(.014, .062, .35), vec3f(.44, .84, 1.32), haze), lut, .26)
        + vec3f(.55, .72, .92) * .35 * pow(mu, 8.);
    let sky = mix(clearSky, overcastSky(d, mu), frame.sun.w)*daylight();

    let ridge = .055 + .14 * noise(vec2f(lon * 2.3 + 9., 2.)) + .055 * noise(vec2f(lon * 7.1, 7.));
    let azSun = saturate(dot(normalize(vec2f(d.x, d.z) + vec2f(1e-4)), normalize(frame.sun.xz + vec2f(1e-4))) * .55 + .45);
    let strata = noise(vec2f(lon * 13., up * 26.));
    let snowPeak = (frame.ambient.rgb * .85 + frame.direct.rgb * (.25 + .65 * azSun) * (1. - frame.sun.w * .8)) * vec3f(.88, .95, 1.);
    let darkCrag = vec3f(.08, .12, .22)*daylight() + frame.ambient.rgb * .28;
    var farFace = mix(darkCrag, snowPeak, smoothstep(.28, .68, strata + up * .8));

    // Nearby forest silhouette reflected in goggles when skiing among trees.
    let forest = terrainMap(vec3f(0.)).y * (1. - bareLand());
    if forest > .05 {
        let crown = .03 + .11 * forest * (.55 + .45 * noise(vec2f(lon * 19., 4.)));
        let pineCol = (vec3f(.02, .065, .06) + vec3f(.22, .30, .38) * strata * .4) * (frame.ambient.rgb * 1.4 + frame.direct.rgb * .22);
        farFace = mix(farFace, pineCol, (1. - smoothstep(crown - .02 - rough * .18, crown + .02 + rough * .18, up)) * saturate(forest * 1.4));
    }

    let ground = (frame.ambient.rgb * .80 + frame.direct.rgb * .40 * saturate(frame.sun.y + .22)) * vec3f(.87, .945, 1.);
    let soft = .010 + rough * .34;
    let far = mix(farFace, sky, smoothstep(ridge - soft, ridge + soft, up));
    return mix(ground, far, smoothstep(-soft, soft, up + .02));
}

// Snow on the skier, in the same light as the snow under the skis: sunny lumps
// stay just below white, and their other side takes the blue of the sky. `lump`
// is how high a place is in its clump, 0 to 1.
fn clinging(n: vec3f, lit: f32, open: f32, lump: f32) -> vec3f {
    let sun = frame.direct.rgb * sunOn(dot(n, frame.sun.xyz)) * lit;
    // The slope he stands on lights him from all sides, from below the most.
    let sky = frame.ambient.rgb * max(skyOn(n), .10) + vec3f(.17, .21, .25) * (.8 - .3 * n.y)*daylight();
    return vec3f(.76, .87, .965) * (sun + sky * open) * mix(.72, 1., lump);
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
    let cloudy = weave != SKIN && weave != HAIR && weave != MIRROR && (m.folds > 0. || weave != 0u);
    let detail = cloudy && away < 26.;
    let ax = dpdx(t.cloth);
    let ay = dpdy(t.cloth);
    let ex = dpdx(t.edge);
    let ey = dpdy(t.edge);
    var hollow = 1.;
    if detail {
        let fine = saturate(1.6 - w * 420.);
        let h = relief(m, weave, t.cloth, t.edge, t.state.z, fine);
        let hx = relief(m, weave, t.cloth + ax, t.edge + ex, t.state.z, fine) - h;
        let hy = relief(m, weave, t.cloth + ay, t.edge + ey, t.state.z, fine) - h;
        let r1 = cross(dy, flat_n);
        let r2 = cross(flat_n, dx);
        let det = dot(dx, r1);
        let slope = (r1 * hx + r2 * hy) * sign(det) / max(abs(det), 1e-12);
        let steep = length(slope);
        // At a seam between pieces the coordinates jump.
        let sane = select(0., min(1., .64 / max(steep, 1e-4)), steep < 6.);
        n = normalize(flat_n - slope * sane);
        if m.folds > 0. {
            hollow = mix(1., .89 + .22 * saturate(h / (m.folds * 1.5)), saturate(t.edge.w + t.state.z));
        }
    }

    var dye = m.main;
    if weave == SKIN {
        if t.edge.x > 0. && away < 26. {
            dye = complexion(m, t.cloth, t.edge.y > 0., w);
        }
    } else {
        dye = painted_cloth(m, t.bind, t.cloth, t.edge.xy, w, max(line.xy, vec2f(.35 * pixel)));
    }
    var gloss = saturate(m.gloss);
    let seam = abs(t.edge.z);
    if m.seam > 0. {
        // A dark join with a row of stitches beside it.
        let join = inside(m.seam * .5 - seam, line.z) * saturate(1.6 - w * 260.);
        dye *= 1. - .62 * join;
        if weave == SHELL || weave == NYLON || weave == LEATHER {
            let run = abs(fract((t.cloth.x + t.cloth.y) / .0085) - .5) * 2.;
            let stitch = inside(.0007 - abs(seam - .0042), line.z) * step(.35, run) * saturate(1.4 - w * 700.);
            dye = mix(dye, dye * .45 + .22, stitch);
        }
    }
    if weave == HAIR {
        let strand = noise(vec2f(t.cloth.x * 900., t.cloth.y * 26.));
        dye *= .72 + .56 * mix(.5, strand, saturate(1.5 - w * 500.));
    }

    // Powder spray recoats the cuffs even after the packed snow on the
    // shoulders wears off. A fall can reach the whole body.
    let cuff = 1.15 - .76 * smoothstep(.22, 1.05, t.bind.y);
    // Sliding presses snow into the weave even on vertical cloth. Leave
    // hard shells, lenses and bare skin at their own retention.
    let cloth = weave == SHELL || weave == NYLON || weave == KNIT || weave == FLEECE;
    let pressed = mix(t.state.y, sqrt(t.state.y), select(.0, .86, cloth));
    let load = max(t.state.y * skier.origin.w * cuff, pressed * skier.state.z);
    var snow = 0.;
    var thick = 0.;
    var snowBlend = 0.;
    var gran = vec3f(0.);
    if load > .004 {
        let s = t.bind;
        let macroC = grain(s * 9.5 + vec3f(2.1, .0, 5.3));
        let medC = grain(s * 24. + vec3f(macroC * 1.5, macroC * 1.1, 7.2));
        let fineC = grain(s * 78. + vec3f(medC * 1.3, 3.7, macroC));
        let clump = .43 * macroC + .34 * medC + .23 * fineC;
        let seamTrap = select(0., exp(-seam * 160.) * .34, m.seam > 0.);
        // Keep the mask in the garment's rest pose. A sleeve keeps the same
        // patch when the elbow straightens or turns over in a fall.
        let foldTrap = (1. - open) * .24;
        let upLedge = smoothstep(-.18, .75, t.ledge) * .46;
        let lie = .31 + upLedge + foldTrap + seamTrap + .18 * skier.state.z;
        let want = saturate(load * lie * 1.35);
        // Thick organic snow patches + delicate frosty powder dusting in seams/cuffs.
        let thresh = .73 - .61 * want;
        let patchMask = smoothstep(thresh, thresh + .14, clump) * smoothstep(.03, .20, want);
        let frost = .36 * smoothstep(.02, .45, want) * smoothstep(.48, .84, medC * .6 + fineC * .4)
            * (.45 + .55 * saturate(upLedge + seamTrap + foldTrap));
        snow = saturate(max(patchMask, frost));
        thick = smoothstep(thresh, thresh + .34, clump) * patchMask;
        snowBlend = saturate(patchMask * .85 + frost * .35);
        // Subtle damp darkened shell border right around thick snow clumps on woven cloth.
        let dampRim = smoothstep(.01, .16, patchMask) * (1. - smoothstep(.25, .62, patchMask))
            * select(0., 1., weave == SHELL || weave == NYLON || weave == KNIT || weave == FLEECE);
        dye *= 1. - .24 * dampRim;
        gloss = max(gloss, .34 * dampRim);
        gran = (vec3f(grain(s * 120.), grain(s * 120. + 11.), grain(s * 120. + 23.)) - .5) * .32;
    }
    // Screen-space 3D bevel normal for caked snow patches (derivatives in uniform control flow).
    let tx = dpdx(thick);
    let ty = dpdy(thick);
    var snowN = n;
    if snowBlend > .001 {
        let r1 = cross(dy, flat_n);
        let r2 = cross(flat_n, dx);
        let det = dot(dx, r1);
        let snowSlope = (r1 * tx + r2 * ty) * sign(det) / max(abs(det), 1e-12);
        let clampedSlope = snowSlope * min(1., 1.8 / max(length(snowSlope), 1e-4)) * .018;
        snowN = normalize(mix(n, normalize(flat_n - clampedSlope + gran * (.35 + .65 * thick)), snowBlend));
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
    // Snow all around lights the skier from below nearly as much as the sky.
    let sky = mix(vec3f(.23, .31, .50), frame.ambient.rgb, max(storm,frame.head.w)) * svf * (.50 + .50 * (n.y * .5 + .5));
    let bounce = vec3f(.72, .83, .98) * (.5 - .5 * n.y) * (.26 + .34 * lit * svf) * (1. - storm * .5)*daylight();
    let fill = (sky + bounce) * shut;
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
        c = mix(c, clinging(snowN, lit, open * svf, thick) + vec3f(.86, .92, .98) * lampLight * .6, snow);
        return Shade(vec4f(air(t.p, c), 0.), veil(t));
    }

    // Pile and folds let a little sun around the edge.
    let wrap = select(select(.10, .28, m.sheen > .4), .34, weave == SKIN);
    let key = frame.direct.rgb * 1.2 * saturate((ndl + wrap) / (1. + wrap)) * lit * mix(1., hollow, .5);
    var c = dye * (fill + key + lampLight);
    if weave == SKIN {
        // Blood under the skin warms the edge of the shadow.
        c += dye * vec3f(.34, .07, .03) * frame.direct.rgb * lit * saturate(.45 - abs(ndl - .05));
    }
    // Metal hides its own colour in what it mirrors.
    let metal = m.metal;
    let tight = exp2(2. + 9. * gloss);
    let tint = mix(vec3f(.045), dye, metal);
    let fresnel = tint + (1. - tint) * pow(1. - saturate(dot(half, v)), 5.);
    var spark = pow(ndh, tight) * (tight + 2.) * .125 * saturate(ndl) * lit;
    if weave == HAIR {
        // Hair shines in a band across the strands.
        let along = normalize(cross(cross(vec3f(0., 1., 0.), n) + vec3f(1e-3), n));
        let s = sqrt(max(0., 1. - pow(dot(along, half), 2.)));
        spark = (.55 * pow(s, 36.) + .25 * pow(s, 9.)) * saturate(ndl + .3) * lit * m.gloss * 2.;
        c += frame.direct.rgb * spark * mix(vec3f(.5), dye * 3., .5);
    } else {
        c += min(frame.direct.rgb * fresnel * spark, vec3f(6.));
        let smooth_ = smoothstep(.25, .8, gloss);
        if smooth_ > 0. {
            let r = reflect(-v, n);
            let edge = tint + (1. - tint) * pow(1. - ndv, 5.) * .8;
            c = c * (1. - metal) + (around(r, 1. - gloss) + lampLight * .45) * edge * smooth_ * shut;
        }
    }
    // Light caught in the pile of cloth at a slant.
    let fuzz = m.sheen * pow(1. - ndv, 3.);
    c += mix(dye, vec3f(.6, .75, 1.), .45) * fuzz * (fill + .35 * frame.direct.rgb * lit * saturate(ndl + .5) + .3 * lampLight);
    c = mix(c, clinging(snowN, lit, open * svf, thick) + vec3f(.86, .92, .98) * lampLight * .6, snow);
    return Shade(vec4f(air(t.p, c), 0.), veil(t));
}
