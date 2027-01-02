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
    // Opacity, high spray, snow from a fall, wearer of the camera.
    state: vec4f,
    visibility: vec4f,
    // Left, right, front and back at the hips and chest.
    contactSnow: array<vec4f, 2>,
    // The same on each bone of head, arms and legs.
    limbSnow: array<vec4f, 20>,
    // Water in the clothes below and above the hips.
    wet: vec4f,
    bones: array<array<vec4f, 2>, 96>,
    table: array<Material, 31>,
    cloth: Cloth
}

@group(2) @binding(0) var<uniform> skier: Skier;

const SHELL = 1u;
const KNIT = 2u;
const FLEECE = 3u;
const LEATHER = 4u;
const SKIN = 5u;
const HAIR = 6u;
const MIRROR = 7u;
const EYE = 8u;

const FLAKES = 7u;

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
    @location(9) @interpolate(perspective, centroid) contact: f32,
    // Cloth pushed together in the crook of a knee or an elbow, and drawn tight, below
    // zero, over its point.
    @location(10) @interpolate(perspective, centroid) crook: f32
}

fn turned(q: vec4f, v: vec3f) -> vec3f {
    return v + 2. * cross(q.xyz, cross(q.xyz, v) + q.w * v);
}

// How far a bone carries everything it holds.
fn carried(real: vec4f, dual: vec4f) -> vec3f {
    return 2. * (real.w * dual.xyz - dual.w * real.xyz + cross(real.xyz, dual.xyz));
}

// Hair in the wind, `long` metres below the place that holds it. What the head holds bends
// into the wind from there. A tail does that on its bones. The locks of both drift apart,
// each in an eddy of its own: `cloth` tells them from each other.
fn tousled(bind: vec3f, cloth: vec2f, long: f32, real: vec4f, j: vec4u, wt: vec4f) -> vec3f {
    let wind = turned(skier.bones[0][0], skier.cloth.wind[5].xyz);
    let speed = length(wind);
    if speed < .5 || skier.cloth.span.z == 0. {
        return vec3f(0.);
    }
    let way = wind / speed;
    var held = 0.;
    for (var i = 0; i < 4; i++) {
        held += select(0., wt[i], j[i] == 5u);
    }
    let out = turned(real, normalize(vec3f(bind.x, 0., bind.z + .02)));
    let down = turned(real, vec3f(0., -1., 0.));
    // As in `character/hair.rs`. The head keeps some of it from what lies behind it.
    let pull = min(.048 * speed, 1.05) * speed * .7;
    let along = way - out * min(dot(way, out), 0.);
    let to = normalize(down * 9.81 + along * pull);
    let bent = (to - down + out * .30 * length(to - down)) * held * long * long / (long + .045);
    let lively = speed * speed / (speed * speed + 160.);
    let eddy = field(vec2f(cloth.x * 7. + 3., skier.cloth.passed.y * .55 - long * 3.)) - .5;
    let apart = field(vec2f(cloth.x * 11. + 40., .5)) - .5;
    let shake = (eddy.xyz * .34 + apart.xyz * vec3f(.42, .50, .42)) * lively * pow(long, 1.4) * 1.75;
    return bent + shake;
}

// Snow that a fall has left on the side `n` of what this bone holds. `trunk` is the coat
// on hips and chest.
fn rubbed(bone: u32, n: vec3f, trunk: vec4f) -> f32 {
    let arm = bone >= 7u && bone <= 13u && bone != 10u;
    let limb = arm || bone == 5u || bone == 14u || bone == 15u || bone == 17u || bone == 18u;
    var out = n.x;
    var coat = trunk;
    if limb {
        coat = skier.limbSnow[bone];
    }
    if arm {
        // Arms hang at a slant on the standing skier.
        let side = select(-1., 1., bone < 10u);
        out = dot(n, vec3f(.697, .717 * side, 0.));
    }
    return dot(coat, max(vec4f(0.), vec4f(out, -out, n.z, -n.z)));
}

// How far a bent knee or elbow pushes the cloth on the side `n` together, -1 to 1. `near` is
// the cosine of half the bend between the bones `a` and `b`.
fn gathered(a: u32, b: u32, n: vec3f, near: f32, w: vec2f) -> f32 {
    let upper = min(a, b);
    let arm = upper == 7u || upper == 11u;
    if max(a, b) != upper + 1u || !(arm || upper == 14u || upper == 17u) {
        return 0.;
    }
    // A knee folds behind, an elbow in front.
    let inner = select(-n.z, n.z, arm);
    let bend = smoothstep(.01, .15, 1. - abs(near));
    return bend * smoothstep(.0, .09, w.x * w.y) * clamp(inner * 1.3 + .38, -1., 1.);
}

// Along a limb of the standing skier and across it, m. Arms hang at a slant.
fn lane(bind: vec3f) -> vec2f {
    let x = abs(bind.x);
    let arm = vec2f(.717 * x - .697 * bind.y, .697 * x + .717 * bind.y);
    return select(vec2f(bind.y, bind.x), arm, x > .2 && bind.y > .9);
}

// Height of the folds across the crook, in parts of their depth. Each has a round back
// and a sharp valley, and runs out before it is round the limb.
fn gathers(at: vec2f) -> f32 {
    let sway = noise(vec2f(at.x * 16., at.y * 13.) + 7.3) - .5;
    let wave = abs(sin(3.14159 * (at.x / .041 + 1.7 * sway)));
    let ends = smoothstep(.22, .62, noise(vec2f(at.x * 24. + 1.7, at.y * 15.)));
    return (sqrt(wave * wave + .015) - .68) * mix(.30, 1., ends);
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
    let moved = carried(real, dual);
    let wind = blown(pos, n.xyz, real, turned(real, n.xyz), slot.x, cloth.x, j, wt);
    var by = wind.by;
    if edge.w > 0. && u32(skier.table[slot.x].weave + .5) == HAIR {
        by += tousled(pos, cloth, .25 * edge.w, real, j, wt);
    }
    let place = turned(real, pos) + moved + by;
    let p = skier.origin.xyz + place;
    // Cloth between two bones that have turned against each other crumples.
    let squeeze = saturate(16. * wt.x * wt.y * (1. - abs(near)));
    // Bind normals keep the patch on the same face through a roll.
    let coat = mix(skier.contactSnow[0], skier.contactSnow[1], smoothstep(.80, 1.14, pos.y));
    var contact = 0.;
    for (var i = 0; i < 4; i++) {
        contact += wt[i] * rubbed(j[i], n.xyz, coat);
    }
    // Beside the lens keep the sleeve in the main pass. Air attenuates
    // the wet length at full resolution. Preserve depth order within it.
    var clip = onScreen(p);
    if frame.shot.x * skier.state.w > 0. && frame.shot.y > -.55 {
        // PoleL and PoleR extend past the hand. Keep the entire shaft
        // together or it disappears between the glove and basket.
        let pole = j.x == 34u || j.x == 35u;
        let reach = select(1. - smoothstep(.70, 1.15, length(p)), 1., pole);
        clip.z = mix(clip.z, clip.w, .90 * reach * smoothstep(-.55, -.18, frame.shot.y));
    }
    return Body(clip, p, wind.n, pos, cloth, edge * vec4f(.25, .25, .25, 1.),
        vec4f(n.w * unshaded(place, wind.n, slot.x), f32(slot.y) / 255., squeeze, f32(slot.z)), slot.x, n.y, skier.visibility[slot.w], contact,
        gathered(j.x, j.y, n.xyz, near, wt.xy));
}

// The standing skier against a body of middle size.
fn stature() -> f32 {
    return select(1., skier.cloth.span.z, skier.cloth.span.z > 0.);
}

// From the shoulder down a sleeve of the standing skier, m, for a body of middle size.
fn sleeveAt(side: f32, along: f32) -> vec3f {
    return stature() * (vec3f(.215 * side, 1.36, 0.) + vec3f(.717 * side, -.697, 0.) * along) + vec3f(0., .14, 0.);
}

// How far down its sleeve a place on the standing skier is. Everything below the chest
// counts as far down.
fn downSleeve(bind: vec3f) -> f32 {
    let side = sign(bind.x);
    return dot(vec3f(.717 * side, -.697, 0.), bind - sleeveAt(side, 0.)) / stature();
}

fn boneHolds(bone: u32, at: vec3f) -> vec3f {
    let b = skier.bones[bone];
    return skier.origin.xyz + turned(b[0], at) + carried(b[0], b[1]);
}

// From the lens to the line between two places, m.
fn passing(a: vec3f, b: vec3f) -> f32 {
    let way = b - a;
    return length(a + way * saturate(-dot(a, way) / dot(way, way)));
}

// How close the middle of an arm passes the lens, m.
fn armPassing(side: f32) -> f32 {
    let upper = select(11u, 7u, side > 0.);
    let elbow = sleeveAt(side, .29);
    return min(passing(boneHolds(upper, sleeveAt(side, .09)), boneHolds(upper, elbow)),
        passing(boneHolds(upper + 1u, elbow), boneHolds(upper + 1u, sleeveAt(side, .54))));
}

// Fades by leaving out samples, so that nothing has to be sorted.
fn veil(t: Body, outside: bool) -> u32 {
    let at = t.pos;
    var solid = skier.state.x * t.visible;
    let worn = frame.shot.x * skier.state.w;
    if worn > 0. {
        // A wide lens cannot draw cloth level with the glass or behind it, and pulls
        // triangles that cross there into shards. A sleeve that swings past in a fall
        // is cut off before then, and below the shoulder. The cuts are narrow, so that
        // the inside that `worn` paints closes the end instead of showing through dots.
        let ahead = straight(t.p).w;
        let sleeve = downSleeve(t.bind);
        var visible = (1. - smoothstep(.50, .54, t.state.w)) * smoothstep(.100, .104, length(t.p))
            * smoothstep(.088, .092, sleeve) * smoothstep(.050, .054, ahead);
        if !outside {
            // Nothing but a sleeve is closed: trousers and the hem are open from above.
            // An arm closer than its own thickness is cut open along its side, and its
            // inside would fill the picture.
            let size = stature();
            if abs(t.bind.x) < .21 * size || t.bind.y < .9 * size {
                visible = 0.;
            } else {
                visible *= smoothstep(.12, .15, armPassing(sign(t.bind.x)));
            }
        }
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

@fragment fn mask(t: Body, @builtin(front_facing) outside: bool) -> @builtin(sample_mask) u32 {
    return veil(t, outside);
}

// The skier under the lake, in the lower half of the basin image.
// Keep the same skinning and visibility. The water bends the image.
@fragment fn submerged(t: Body, @builtin(front_facing) outside: bool) -> @location(0) vec4f {
    // The full-size depth pass decides which pixels are under water.
    // Cutting the small image too leaves holes at the waterline.
    let depth = max(0., frame.shot.y - t.p.y);
    if depth > .88 || (veil(t, outside) & 1u) == 0u { discard; }
    let dye = skier.table[t.slot].main;
    let light = frame.ambient.rgb + frame.direct.rgb * saturate(dot(t.n, frame.sun.xyz));
    let tint = exp(-vec3f(6.8, 2.8, 1.4) * (depth + .085));
    let opacity = .94 * (1. - smoothstep(.21, .88, depth));
    let cloth = dye * tint + vec3f(.003,.034,.062) * (1. - tint);
    return vec4f(light * cloth * opacity, opacity);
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

// How many times longer the cloth is now than it was sewn, along its longest
// pull. Takes the steps across a pixel at rest and as worn.
fn stretched(ax: vec3f, ay: vec3f, bx: vec3f, by: vec3f) -> f32 {
    let rest = vec3f(dot(ax, ax), dot(ax, ay), dot(ay, ay));
    let now = vec3f(dot(bx, bx), dot(bx, by), dot(by, by));
    let det = max(rest.x * rest.z - rest.y * rest.y, 1e-20);
    let half = .5 * (now.x * rest.z - 2. * now.y * rest.y + now.z * rest.x) / det;
    let area = (now.x * now.z - now.y * now.y) / det;
    return sqrt(max(half + sqrt(max(half * half - area, 0.)), 1e-6));
}

// Share of a pixel on the positive side of a signed distance.
fn inside(d: f32, w: f32) -> f32 {
    return saturate(d / max(w, 1e-5) + .5);
}

// A freckle stays inside its cell. Small spots have more room to wander.
// Its centre is fixed as the skin control brings out the fainter marks.
fn freckle(p: vec2f, full: f32) -> f32 {
    let cell = floor(p);
    let seed = vec2f(hash(cell), hash(cell + 37.));
    let reach = .14 + .16 * fract(dot(seed, vec2f(7.3, 13.7)));
    let centre = mix(vec2f(reach), vec2f(1. - reach), seed);
    let depth = saturate(1.3 * fract(dot(seed, vec2f(19., 5.))) - .3);
    let r = length(fract(p) - centre) / reach;
    return depth * (1. - smoothstep(.31, .72 + .28 * full, r));
}

// The skin of the head. `uv`: metres to the left and up from the middle of the head.
// `edge`: metres into the red of the lips and into dark hairs, metres ahead on the middle
// face, and how much blood the cold has brought up. `ahead`: metres in front of the ears.
fn visage(m: Material, uv: vec2f, edge: vec4f, ahead: f32, w: f32, line: vec2f) -> vec3f {
    let x = abs(uv.x);
    let fine = saturate(1.5 - w * 900.);
    let fleck = grain(vec3f(uv * 420., 4.7));
    let blotch = grain(vec3f(uv * 90., 1.3));
    let cold = saturate(edge.w * (.8 + .4 * blotch));
    var c = mix(m.main, m.second, .52 * cold);
    c *= 1. + (.05 + .08 * cold) * fine * (fleck - .5);
    let lip = m.second * vec3f(.92, .74, .84) * (.92 + .16 * fine * grain(vec3f(uv.x * 900., uv.y * 160., 2.)));
        // On dark skin they are lighter and warmer than the skin, or the mouth is a hole.
    let deep = 1. - smoothstep(.03, .22, m.main.r);
    c = mix(c, lip + vec3f(.044, .014, .014) * deep, .62 * inside(edge.x, line.x + .0018));
    let front = smoothstep(.030, .066, ahead);
    // Freckles over nose and cheeks. The back of the head shares their UVs.
    let freckles = -min(m.pattern, m.folds);
    if freckles > 0. {
        // Higher settings carry the spray over the cheekbones.
        let full = smoothstep(.5, 1., freckles);
        let cheek = smoothstep(.052 + .015 * full, .018 + .024 * full, x);
        let where_ = front * cheek * smoothstep(.022, .034, uv.y) * smoothstep(.064, .050, uv.y);
        if where_ * fine > 0. {
            // Cross two sparse scatters at different scales so gaps, pairs and
            // clusters can form even where the cheeks face the camera head on.
            let p = uv * 278. + vec2f(1.3, -.9) * blotch;
            let q = mat2x2f(1.08, .79, -.79, 1.08) * p + 73.;
            let spots = max(freckle(p, full), .62 * freckle(q, full));
            c *= mix(vec3f(1.), vec3f(.62, .47, .38), spots * where_ * freckles * fine);
        }
    }
    // The nostrils: two small soft hollows, drawn where they are and not by the mesh.
    let hole = length((vec2f(x, edge.z) - vec2f(.0076, .1090)) / vec2f(.0034, .0062));
    let below = smoothstep(.0400, .0360, uv.y) * smoothstep(.0290, .0325, uv.y);
    c *= mix(vec3f(1.), vec3f(.40, .25, .21), .80 * smoothstep(1.15, .40, hole) * below);
    // The ridge above the eyes shelters the socket, even under open sky.
    let socket = (vec2f(x, uv.y) - vec2f(.031, .077)) / vec2f(.028, .014);
    let shade = exp(-dot(socket, socket)) * front;
    c *= 1. - vec3f(.24, .32, .36) * shade;
    // Smile lines fade into the cheeks. Keep the finer creases soft
    // enough to disappear as the face gets smaller in the picture.
    if m.span.w > 0. {
        let a = saturate((.036 - uv.y) / .036);
        let smile = (x - .0205 - .0125 * a * (2. - a)) / .0024;
        var lines = .38 * exp(-smile * smile) * smoothstep(.038, .030, uv.y) * smoothstep(-.004, .008, uv.y);
        let bag = (uv.y - .059 - 12. * (x - .032) * (x - .032)) / .0016;
        lines += .28 * exp(-bag * bag) * smoothstep(.016, .022, x) * smoothstep(.049, .041, x);
        let temple = smoothstep(.050, .054, x) * smoothstep(.066, .056, x);
        let corner = uv.y - .070 + .0006 * (blotch - .5);
        let crow = min(abs(corner + .25 * (x - .049)), abs(corner - .42 * (x - .049)));
        lines += .16 * smoothstep(.0013, .0002, crow) * temple * fine;
        let forehead = uv.y - .113 - 1.8 * x * x + .001 * (blotch - .5);
        let row = min(abs(forehead), abs(forehead - .009 + .001 * blotch));
        lines += .13 * smoothstep(.0016, .0002, row) * smoothstep(.042, .020, x) * fine;
        c *= mix(vec3f(1.), vec3f(.66, .50, .44), min(lines, 1.) * m.span.w * front);
    }
    // The fold over the eye.
    let fold = (edge.y + .0026) / .0008;
    c *= 1. - .30 * exp(-fold * fold) * smoothstep(.0735, .0755, uv.y);
    // A beard of a few days, from the ears under the nose and down to the neck.
    if m.pattern > 0. {
        // Over 1 a full beard grows out of it, whose edge it softens.
        let long = step(1., m.pattern);
        let top = mix(.029, .004, smoothstep(.016, .038, x)) + .085 * smoothstep(.044, .073, x) + .004 * long;
        // It ends in a line from the lobe of the ear to the throat.
        let low = uv.y + .012 + .046 * smoothstep(.004, .062, ahead);
        var area = smoothstep(.006, -.007, uv.y - top) * smoothstep(-.005, .004, low) * smoothstep(-.002, .010, ahead);
        if m.pattern < 1. {
            // A few days of growth thins over the cheek and rises in front of
            // the ear. Keep the denser roots under a full beard.
            let side = smoothstep(.032, .048, x);
            let cheek = max(.008, .086 - 1.10 * ahead) + .010 * (blotch - .5);
            area *= 1. - side * smoothstep(cheek - .024, cheek + .012, uv.y);
        }
        let root = grain(vec3f(uv, ahead) * 1500.);
        // Fair hair would not be seen, so the shade of its roots is.
        let hair = min(m.trim * .8 + m.main * .12, m.main * vec3f(.66, .60, .55));
        c = mix(c, hair, (m.pattern - long) * area * (.80 + .40 * root * fine) * (1. - inside(edge.x, line.x + .002)));
    }
    // Brows: from over the inner corner of the eye up and out, thinner to the end.
    let t = saturate((x - .014) / .039);
    // Let the taper fall just below the inner corner to keep the face at rest.
    let middle = .0915 + m.span.y + (.0034 + m.span.z) * sin(t * 2.7) - .0026 * t * t;
    let ends = min(.28 * (x - .0118), .5 * (.0535 - x));
    let arch = min(m.span.x * mix(.80, 1., smoothstep(0., .3, t)) * mix(1., .30, smoothstep(.45, 1., t)) - abs(uv.y - middle), ends);
    // Single hairs break up the border of brows and lashes.
    let hairs = grain(vec3f((x - uv.y * .8) * 1500., (uv.y + x * .3) * 260., 8.));
    let frayed = (hairs - .5) * .0008 * fine;
    let brow = max(inside(edge.y + frayed, line.y + .0012), inside(arch + frayed, w + .0023) * step(.045, ahead));
    // Black ones let less of the skin through.
    let black = smoothstep(.06, .01, m.trim.g);
    c = mix(c, m.trim * .55 + m.main * .05, brow * min(.70 + .12 * black + .18 * (hairs - .5) * fine, .91));
    return mix(c, m.trim * .12, smoothstep(.012, .02, edge.y));
}

// An eye that looks straight ahead. `at`: metres to the left and up from its middle.
fn gazing(m: Material, at: vec2f, w: f32) -> vec3f {
    // The upper lid overlaps the iris. The corners of the eye sit
    // deeper than its centre and pick up the warmth of the lids.
    let q = at - vec2f(0., .0007);
    let r = length(q);
    let rim = smoothstep(.0049, .0064, r);
    let glow = .80 + .85 * smoothstep(.001, -.005, q.y);
    var iris = m.second * glow * (1. - .70 * rim);
    iris = mix(iris, m.trim, inside(.0028 - r, w + .0004));
    let corner = smoothstep(.004, .014, abs(at.x));
    let white = m.main * mix(vec3f(.72), vec3f(.39, .29, .26), corner);
    let seen = mix(white, iris, inside(.0066 - r, w + .0006));
    let shade = smoothstep(-.002, .0048, at.y + .0015 * corner);
    return seen * mix(1., .26, shade);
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

// Paint on the shell of a helmet, `kind` as in `Pattern`. `edge`: metres into the lower
// shell and into the rubber along its rim.
fn shell(m: Material, kind: u32, bind: vec3f, edge: vec2f, w: f32, line: vec2f) -> vec3f {
    let off = abs(bind.x);
    var c = mix(m.main, m.second, inside(edge.x, line.x));
    if kind == 1u {
        // The back in the second colour, on a slant.
        let d = -bind.z - .012 - .45 * (bind.y - m.span.x - .13);
        c = mix(mix(c, m.second, inside(d, w)), m.trim, inside(.0035 - abs(d), w));
    } else if kind == 2u {
        c = mix(c, m.trim, inside(max(.0105 - off, .0035 - abs(off - .0195)), w));
    } else {
        // One broad stripe from front to back.
        c = mix(c, m.trim, inside(min(.0205 - off, -edge.x), w));
    }
    return mix(c, vec3f(.016, .017, .020), inside(edge.y, line.y));
}

// Coverage across the warp and weft. A thread narrower than a pixel
// covers at most its own width, even directly under the pixel centre.
fn yarnBand(d: vec2f, radius: f32, w: f32) -> vec2f {
    return min(saturate((radius - abs(d)) / w + .5), vec2f(2. * radius / w));
}

// Colours of a piece. `at` is metres around and along it, `bind` its place on
// the standing skier, `w` the width of a pixel and `line` that of its edges, m.
fn painted_cloth(m: Material, piece: Body, w: f32, line: vec2f, real: f32) -> vec3f {
    let bind = piece.bind;
    let at = piece.cloth;
    let edge = piece.edge.xy;
    let kind = u32(m.pattern + .5);
    if kind >= 8u {
        return shell(m, kind - 8u, bind, edge, w, line);
    }
    let size = abs(m.span.z);
    let q = at / size;
    let soft = w / size;
    var c = m.main;
    var two = 0.;
    var three = 0.;
    switch kind {
        case 1u: {
            // Cut the blocks from one print. The coordinates around a sleeve
            // or the chest wrap at a seam, so the two sides would never meet.
            // Ease the diagonal out over the arms so it wraps around each cuff.
            let across = .19 * (2. * smoothstep(-.27, .27, bind.x) - 1.);
            // Jacket, hood and trousers in the material table.
            let sewn = piece.slot == 9u || piece.slot == 10u || piece.slot == 13u;
            let d = select(q.y + .42 * q.x, (bind.y + .42 * across) / size, sewn);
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
            // Cross two sets of coloured yarns. A wide band carries the
            // trim, with one thread down the middle and two at its edges.
            let k = abs(fract(q / .096) - .5) * .096;
            let band = yarnBand(k, .020, soft);
            let guard = yarnBand(k - .026, .0024, soft);
            let stripe = yarnBand(k, .0013, soft);
            let pin = yarnBand(k - .015, .0008, soft);
            let colour = band + guard;
            let trim = .14 * band + .81 * stripe + .54 * pin;
            // Resolve to the average dye shares beyond a single check.
            let far = smoothstep(.016, .052, soft);
            two = mix(.5 * (colour.x + colour.y), .49, far);
            three = mix(.5 * (trim.x + trim.y), .098, far);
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
        case FLAKES: {
            // Fold the repeat onto one of eight arms. Filter the fork
            // and stem together so the diagonals never turn into dots.
            let row = floor(q.y / .074);
            let g = abs(fract(q / .074 + vec2f(.5 * row, 0.)) - .5) * .074;
            let a = max(g.x, g.y);
            let b = min(g.x, g.y);
            let along = max(a, (a + b) * .7071);
            let side = min(b, (a - b) * .7071);
            let stem = min(.0018 - side, .026 - along);
            let fork = min(.020 - along, .0016 - .8 * abs(side - .75 * (along - .012)));
            let centre = .0050 - g.x - g.y;
            let bead = .0038 - (.037 - g.x + g.y);
            let border = .0016 - abs(g.y - .033);
            let far = smoothstep(.002, .011, soft);
            two = mix(inside(max(stem, fork), soft), .20, far);
            three = mix(inside(max(max(centre, bead) * .7071, border), soft), .10, far);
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
    if u32(m.weave + .5) == HAIR {
        return c;
    }
    if m.span.w < 0. {
        return mix(c, m.trim, inside(edge.y, line.y));
    }
    // Piping, which stays as wide as a pixel from afar, up to twice its width.
    let half = clamp(.55 * line.y, m.span.w, 2. * m.span.w);
    return mix(c, m.trim, inside(half - abs(edge.y), line.y) * real * step(1e-5, m.span.w));
}

// Whole turns where the cloth wraps. The hat has 48 ribs, with twice
// as many on the finer knit of the gaiter.
fn knit_rib(x: f32) -> f32 {
    return .5 + .5 * cos(x * (48. / .09));
}

// Stockinette on the Flakes scarf. Each stitch has two rising legs
// and the next row tucks under them. The neck wraps at radius 13 cm.
fn knit_stitch(at: vec2f) -> f32 {
    let x = abs(fract(at.x * (144. / (6.2831853 * .13))) - .5);
    let y = abs(fract(at.y / .0045 - 1.17 * x) - .5);
    let wale = .15 + .85 * smoothstep(0., .22, min(x, .5 - x));
    return wale * (1. - smoothstep(0., .50, y));
}

// Height in metres. Long loose folds cross shorter ones at an elbow or
// knee. Keep both on the cloth as it moves, and filter them separately.
fn relief(m: Material, weave: u32, at: vec2f, edge: vec4f, squeeze: f32, fine: f32, macro_w: f32, folds: vec2f, pocket: f32) -> f32 {
    var h = 0.;
    if m.folds > 0. && folds.x > 0. {
        let warp = field(at * vec2f(6., 8.) + 3.).xy - .5;
        let broad = crease(noise(vec2f(at.x * 5., at.y * 14. + at.x * 5.) + warp));
        let pinch = crease(noise(vec2f(at.x * 10., at.y * 28. - at.x * 8.) + 11. - warp));
        // A broad roll and a sharper valley under compression. Shell cloth
        // holds a crease even where softer materials would lie flat.
        let slack = saturate(edge.w + .8 * squeeze);
        let roll = folds.x * (broad * broad - .28);
        let valley = folds.y * (.16 - pinch * pinch * pinch) * (.52 + .48 * squeeze);
        h = m.folds * slack * (roll + valley) * select(1., 3.2, weave == SHELL);
    }
    if weave == SHELL {
        // Raised pocket inside the pack's zip. The piping itself sits
        // in a groove, with a gathered lip on either side.
        let seam = abs(edge.z);
        let pull = exp(-seam * 100.);
        h += .008 * pocket * smoothstep(.003, .042, -edge.y);
        h -= .0022 * pull;
        if macro_w > 0. {
            let crimp = noise(at * vec2f(49., 113.)) - .5;
            h += macro_w * crimp * (.00055 + .00145 * pull);
        }
    }
    if macro_w > 0. {
        if weave == KNIT && m.pattern == f32(FLAKES) {
            h += fine * .000225 * (knit_stitch(at) - .31);
        } else if weave == KNIT {
            // Rounded vertical ribs and paired loops of yarn.
            let rib = knit_rib(at.x);
            let pair = 4. * rib * (1. - rib);
            let row = at.y * (6.2831853 / .0075) + 2.8 * rib;
            let looped = (.3 + .7 * pair) * (.35 + .65 * cos(row));
            h += macro_w * .00095 * rib + fine * .00037 * looped;
        } else if weave == FLEECE && m.folds > 0. {
            // Fine pile follows the curl of the larger tufts. Keep the
            // strands softer than the checks that run through them.
            let tuft = field(at * vec2f(96., 115.));
            let nap = noise(at * vec2f(301., 246.) + 1.4 * tuft.yz);
            let tip = noise(at * vec2f(668., 514.) - tuft.yz);
            h += macro_w * .00145 * (tuft.x - .5) + fine * (.00085 * (nap - .5) + .00049 * (tip - .5));
        } else if weave == FLEECE {
            // The plinth and hat trim use the original coarse, rigid pile.
            h += macro_w * .0026 * (noise(at * 92.) - .5) + fine * .0018 * (noise(at * 340.) + .45 * noise(at * 700.));
        }
    }
    if fine > 0. {
        if weave == LEATHER {
            h += fine * .00035 * noise(at * 580.);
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

// A close lens resolves the snowy crags of the environment map. At
// playing distance retain just a soft ridge between the sky and snow.
fn mirrored(d: vec3f, pixel: f32) -> vec3f {
    let near = 1. - smoothstep(.0007, .0035, pixel);
    let level = d.xz / max(length(d.xz), 1e-3);
    let ridge = .04 + .24 * noise(level * 1.4 + 7.) + .05 * noise(level * 4.5 + 3.);
    // Pale over the ridge and deep above, as a small dome shows it.
    let up = max(d.y, mix(.16, .025, near));
    let sky = envReflect(normalize(vec3f(d.x, up, d.z)), mix(.09, .015, near))
        * (1. + .55 * exp(-6. * max(d.y - ridge, 0.)));
    // Below, the snow at the skier's feet lies in the shade of jacket and nose.
    let snow = envReflect(normalize(vec3f(level.x, min(d.y, -.12) - .15, level.y)), .4) * mix(.42, 1., smoothstep(-.95, .05, d.y));
    let forest = terrainMap(vec3f(0.)).y * (1. - bareLand());
    let hill = mix(snow * vec3f(.42, .50, .62), snow * vec3f(.10, .15, .16), saturate(forest * 1.4));
    // Its foot fades into the snow before it.
    let land = mix(snow, hill, smoothstep(-.12, .55 * ridge, d.y));
    let horizon = mix(ridge, .07, near);
    return mix(land, sky, smoothstep(horizon - .05, horizon + .07, d.y));
}

// Snow on the skier, matching the snow underfoot: crisp sunlit snow albedo,
// realtime alpine diffuse IBL, backlit icy-blue subsurface rim, and delicate crystal glint.
fn clinging(n: vec3f, v: vec3f, s: vec3f, lit: f32, open: f32, thick: f32, crystals: f32) -> vec3f {
    let sun = frame.sun.xyz;
    let ndl = dot(n, sun);
    let direct = frame.direct.rgb * sunOn(ndl) * lit;
    let ibl = envDiffuse(n) * .68;
    let sky = mix(frame.ambient.rgb * skyOn(n) + vec3f(.16, .20, .25) * (.82 - .32 * n.y) * daylight(), ibl, .48);
    // Soft backlit icy-cyan subsurface glow through thin powder edges on shoulders & knees.
    let sss = vec3f(.48, .82, 1.0) * pow(saturate(dot(v, -sun)), 2.5) * (.08 + .16 * lit) * (1. - .45 * thick) * daylight();
    // Crisp micro-crystal snow glint in direct sunlight.
    let h = normalize(sun + v);
    let sparkCell = grain(s * 340.);
    let glint = crystals * smoothstep(.84, .99, sparkCell) * pow(saturate(dot(n, h)), 28.) * lit * frame.direct.w * 1.4;
    let base = vec3f(.89, .955, 1.0) * (direct + sky * open) * mix(.84, 1.03, thick);
    return base + sss + frame.direct.rgb * glint;
}

// The alpha stays 0: the camera travels with the skier, and the last pass blurs
// only what has alpha.
struct Shade {
    @location(0) color: vec4f,
    @builtin(sample_mask) samples: u32
}

@fragment fn worn(t: Body, @builtin(front_facing) outside: bool) -> Shade {
    let m = skier.table[t.slot];
    let weave = u32(m.weave + .5);
    let away = length(t.p);
    let v = -t.p / away;
    let dx = dpdx(t.p);
    let dy = dpdy(t.p);
    // Taken here because derivatives must stay outside the branches.
    let sewn = array<vec3f, 2>(dpdx(t.bind), dpdy(t.bind));
    // Width of a pixel on the cloth, m.
    let pixel = length(fwidth(t.p));
    // Never far from its width in the world: at a crown the coordinates run
    // together, and where two pieces meet they jump.
    let cloth_width = length(fwidth(t.cloth)) * .7;
    let w = clamp(cloth_width, 1e-5, 2. * pixel);
    // Filter the weave by its own footprint even on the rolled edges
    // where the cloth can cover many thread widths in a single pixel.
    let yarn_width = max(cloth_width, .4 * pixel);
    let panel = 1. - smoothstep(2., 4., cloth_width / max(pixel, 1e-6));
    let yarn = (1. - smoothstep(.0012, .0032, yarn_width)) * panel;
    // Shoulder straps in pack.rs span both bound edges in a single
    // triangle strip. Fold the distance here, after interpolation.
    var edges = t.edge;
    let sack = t.slot == 19u && edges.w > .12;
    if t.slot == 19u && edges.y < -.24 {
        edges.z -= abs(t.cloth.x);
    } else if sack && abs(edges.y) < abs(edges.z) {
        // The zip sits in the piping. Measure its width across that
        // edge too, including where it turns across the top of the pack.
        edges.z = -edges.y;
    }
    let step_ = fwidth(edges);
    let line = clamp(step_, vec4f(1e-5), vec4f(1.5 * pixel));
    // Metres to a line grow by one for each metre. Where they grow by far more, two panels
    // meet that know of different lines, and there is none.
    let real = select(vec4f(1.), smoothstep(vec4f(4.), vec4f(2.5), step_ / max(pixel, 1e-6)), weave < SKIN);
    let flat_n = normalize(t.n);
    var n = flat_n;
    let open = saturate(t.state.x);

    // Folds, puckers and stitches, from differences on the surface.
    let cloudy = weave != HAIR && weave < MIRROR && (m.folds > 0. || weave != 0u);
    let detail = cloudy && away < 26.;
    // The pattern coordinates wrap at the front of each leg and where
    // sleeves meet the body. A crease can run straight across that cut.
    let at = select(t.cloth, t.bind.xy + t.bind.z * vec2f(.78, -.36), weave == SHELL);
    let ax = dpdx(at);
    let ay = dpdy(at);
    let ex = dpdx(edges);
    let ey = dpdy(edges);
    let woven = weave == SHELL || weave == KNIT;
    // Slot::Pack carries the signed distance to its zip in the piping channel.
    let pocket = select(0., real.y, sack);
    var hollow = 1.;
    if detail {
        let fine = select(saturate(1.6 - w * 420.), yarn, weave == KNIT || (weave == FLEECE && m.folds > 0.));
        let width = select(select(w, yarn_width, woven), .70 * pixel, weave == SHELL);
        let large = select(saturate(1.95 - width * 220.), 1. - smoothstep(.003, .006, width), weave == KNIT);
        let continuous = select(panel, 1., weave == SHELL);
        let macro_w = large * select(1., continuous, woven);
        let folds = continuous * (1. - smoothstep(vec2f(.012, .005), vec2f(.031, .015), vec2f(width)));
        // Drawn tight, the cloth has no small folds either.
        let squeeze = t.state.z * saturate(1. + t.crook);
        let taut = 1. - .7 * saturate(-t.crook);
        let h = relief(m, weave, at, edges, squeeze, fine, macro_w, folds * taut, pocket);
        var hx = relief(m, weave, at + ax, edges + ex, squeeze, fine, macro_w, folds * taut, pocket) - h;
        var hy = relief(m, weave, at + ay, edges + ey, squeeze, fine, macro_w, folds * taut, pocket) - h;
        // Leather and thick fleece fold less than a shell.
        let deep = saturate(t.crook) * folds.x * min(m.folds * 9., .0125);
        var valley = 0.;
        if deep > .0001 {
            let g = gathers(lane(t.bind));
            hx += deep * (gathers(lane(t.bind + sewn[0])) - g);
            hy += deep * (gathers(lane(t.bind + sewn[1])) - g);
            valley = saturate(-g * 1.7) * deep / .0125;
        }
        let r1 = cross(dy, flat_n);
        let r2 = cross(flat_n, dx);
        let det = dot(dx, r1);
        let slope = (r1 * hx + r2 * hy) * sign(det) / max(abs(det), 1e-12);
        let steep = length(slope);
        // At a seam between pieces the coordinates jump.
        let sane = select(0., min(1., (.68 + .5 * saturate(t.crook)) / max(steep, 1e-4)), steep < 6.);
        n = normalize(flat_n - slope * sane);
        if m.folds > 0. {
            hollow = (1. - .34 * saturate(-h / m.folds)) * (1. - .62 * valley);
        }
    }

    if !outside {
        // Only a lens on the helmet sees the inside of a sleeve, over the end
        // where it is cut off. Flat plain cloth there closes the end.
        n = v;
        hollow = 1.;
    }

    var dye = m.main;
    if !outside {
        // No pattern goes round the inside.
    } else if weave == SKIN {
        dye = visage(m, t.cloth, t.edge, t.bind.z, w, line.xy);
    } else if weave == EYE {
        dye = gazing(m, t.cloth, w);
    } else {
        dye = painted_cloth(m, t, w, max(line.xy, vec2f(.35 * pixel)), real.y);
    }
    var gloss = saturate(m.gloss);
    // The moulded rubber at the rim stays dull against the clear coat.
    if t.slot == 3u && weave == 0u {
        gloss = mix(gloss, .19, inside(edges.y, line.y));
    }
    if detail && woven && yarn > 0. {
        let fibre = noise(t.cloth * vec2f(280., 425.)) - .5;
        if weave == SHELL {
            // Ripstop threads cross every 6 mm. Keep the mean dye at distance.
            let gap = abs(fract(t.cloth / .006) - .5) * .006;
            let grid = inside(.00030 - min(gap.x, gap.y), max(yarn_width, .00045));
            dye *= 1. + yarn * (.215 * fibre + .079 * (grid - .19));
        } else if m.pattern == f32(FLAKES) {
            dye *= 1. + yarn * (.21 * fibre + .24 * (knit_stitch(t.cloth) - .31));
        } else {
            dye *= 1. + yarn * (.34 * fibre + .16 * (knit_rib(t.cloth.x) - .5));
        }
    }
    let seam = abs(edges.z);
    if m.seam > 0. {
        // A dark join with a row of stitches beside it. The new people tell the
        // sides apart, and have the row on one of them.
        let join = inside(m.seam * .5 - seam, line.z) * saturate(1.6 - w * 260.) * real.z;
        dye *= 1. - .62 * join;
        // Rolled panels meet in a shaded channel wider than the thread.
        // Conserve its width as it shrinks below a pixel.
        if weave == SHELL || weave == LEATHER {
            let width = .006 + .5 * pixel;
            hollow *= 1. - .40 * real.z * exp(-seam / width) * (.006 / width);
        }
        if yarn > 0. && (weave == SHELL || weave == LEATHER) {
            let run = abs(fract((t.cloth.x + t.cloth.y) / .0085) - .5) * .0085;
            let thread = inside(run - .0015, yarn_width);
            let row = step(0., edges.z) * real.z;
            let stitch = row * inside(.0006 - abs(seam - .0042), line.z) * thread * yarn;
            dye *= 1. - .21 * exp(-seam * 210.) * real.z * yarn;
            dye = mix(dye, dye * .72 + .10, stitch);
        }
    }
    // Slot::Zip also covers the cuff tabs, which have no centre seam.
    // Stagger the two rows of teeth and let them blend into a narrow
    // line once the camera can no longer resolve them.
    if t.slot == 12u && seam < .012 && w < .0055 {
        let pitch = .0046;
        let phase = t.cloth.y / pitch + .5 * step(0., t.edge.z);
        let tooth = inside(.00155 - abs(fract(phase) - .5) * pitch, yarn_width);
        let coil = mix(dye * .32, dye * .76 + .055, mix(.66, tooth, yarn));
        let band = inside(.00275 - seam, line.z) * (1. - smoothstep(.002, .0055, w));
        let welt = inside(.00048 - abs(seam - .0046), line.z);
        dye = mix(dye * (1. - .25 * yarn * welt), coil, band);
        gloss = mix(gloss, .32, band);
    }
    // Share of skin in what is seen.
    var flesh = select(0., 1., weave == SKIN);
    if weave == HAIR {
        let near = noise(vec2f(t.cloth.x * 1500., t.cloth.y * 14.));
        let strand = .6 * near + .4 * noise(vec2f(t.cloth.x * 420., t.cloth.y * 9.));
        let luma = dot(dye, vec3f(.299, .587, .114));
        dye = mix(vec3f(luma), dye, .94);
        dye *= .80 + .40 * mix(.5, strand, saturate(1.5 - w * 500.));
        // Single hairs begin on the skin.
        let bare = saturate(t.edge.y * 160.);
        if bare > 0. {
            let thread = mix(.5, noise(vec2f(t.cloth.x * 1500., t.cloth.y * 40.)), .6 * saturate(1.5 - w * 300.));
            flesh = smoothstep(thread - .45, thread + .45, 1.5 * bare - .25);
            dye = mix(dye, m.trim, flesh);
        }
    }

    // Loose snow hits boots and sleeves first. In the bind pose a hand
    // stays outboard even when both arms come together in a tuck. Use
    // those coordinates for the grains too so they move with the cloth.
    let lowHem = 1. - smoothstep(.10, .30, t.bind.y);
    let top = m.span.z < 0.;
    let cloth = weave == SHELL || weave == KNIT || weave == FLEECE;
    let soaked = mix(skier.wet.x, skier.wet.y, smoothstep(.86, 1.04, t.bind.y));
    if soaked > .01 && (cloth || weave == LEATHER) {
        // Water fills the air between the threads, so less light finds its way back
        // out. It runs down, so shoulders and knees dry first and hems and cuffs last.
        let patchy = grain(t.bind * 7. + 2.7) * .65 + grain(t.bind * 26.) * .35;
        let drains = .30 * saturate(t.ledge) + .16 * saturate(t.bind.y - .2)
            - .22 * smoothstep(.10, .0, abs(t.bind.y - .90)) - .22 * lowHem;
        let damp = smoothstep(.10, .48, soaked * 1.25 - .62 * patchy - drains + .12) * (1. - flesh);
        let deep = select(.54, .44, weave == KNIT || weave == FLEECE);
        // The colour that is left is fuller.
        let full = dye / max(max(dye.x, max(dye.y, dye.z)), .02);
        dye *= mix(vec3f(1.), deep * mix(vec3f(1.), full, .22), damp);
        gloss = mix(gloss, max(gloss, select(.40, .62, weave == SHELL || weave == LEATHER)), damp);
    }
    let cuff = smoothstep(.33, .56, abs(t.bind.x))
        * (1. - smoothstep(1.34, 1.5, t.bind.y)) * (1. - lowHem);
    // As the coat thins, body warmth clears the jacket and sleeves
    // before the shins. Keep the spray load on boots and skis.
    let warmth = smoothstep(.42, .96, t.bind.y) * (1. - smoothstep(1.48, 1.68, t.bind.y));
    let crust = mix(min(t.contact, skier.state.z), skier.state.z, .16 + .84 * lowHem);
    let remaining = max(0., crust - .22 * warmth) * (1. - .18 * warmth);
    let packed = mix(t.state.y, sqrt(t.state.y), select(.0, .86, cloth)) * remaining;
    // Loose powder settles on the shoulder yoke, the hood and the top
    // of a pack. Use the resting slope so a turn cannot shake it on/off.
    let shelf = smoothstep(.34, .88, t.ledge);
    let trap = select(0., .34 * shelf + .16 * saturate(t.state.z + (1. - hollow) * 2.), cloth);
    // Hands sit low in the bind pose. Give gloves and sleeves the
    // jacket's faster thaw, with a little pickup from low spray.
    let high = max(smoothstep(.34, 1.32, t.bind.y), .86 * cuff);
    let received = mix(skier.origin.w, max(skier.state.y, skier.state.z), high);
    let loose = t.state.y * received * (.16 + .88 * lowHem + .21 * cuff - .07 * warmth + trap);
    let load = select(0., max(loose, packed), outside);
    var snow = 0.;
    var thick = 0.;
    var snowBlend = 0.;
    var gran = vec3f(0.);
    let crystals = 1. - smoothstep(.0015, .005, pixel);
    let crumbs = 1. - smoothstep(.004, .013, pixel);
    if load > .004 {
        let s = t.bind;
        // Streaks on the topsheet follow the ski. Break the edge into
        // little beads at a separate scale from the length of the drift.
        let stretch = select(vec3f(1.), vec3f(1.52, 1., .67), top);
        let driftCell = grain(s * stretch * 19. + vec3f(1.3, .7, 4.1));
        let lumps = grain(s * stretch * 58. + vec3f(driftCell * 1.8, .0, 5.3));
        // What is too small to be seen from here is not worked out.
        var grit = .5;
        var flecks = .5;
        var ridges = .5;
        if crumbs > 0. {
            grit = mix(.5, grain(s * 126. + vec3f(lumps, 3.7, 1.9)), crumbs);
            ridges = mix(.5, grain(s * stretch * 173. + 23.), crumbs);
        }
        if crystals > 0. {
            flecks = mix(.5, grain(s * 315. + 11.), crystals);
        }
        // From inside the helmet a sleeve is half a metre away. Break the
        // crumbs on cloth into powder there.
        let close = select(1. - smoothstep(.0011, .0024, pixel), 0., top);
        var fine = .5;
        if close > 0. {
            fine = mix(.5, .6 * grain(s * 430. + 31.) + .4 * grain(s * 990. + 7.), close);
        }
        // Cloth pulled long over a bent wrist sheds its snow. The pattern
        // would smear along it.
        let taut = select(smoothstep(.34, .74, 1. / stretched(sewn[0], sewn[1], dx, dy)), 1., top);
        let seamTrap = select(0., exp(-seam * 145.) * .42, m.seam > 0.);
        let fold = saturate((1. - hollow) * 3.2 + t.state.z * .75);
        let keep = mix(.26, 1., smoothstep(.18, .68, max(max(t.ledge, lowHem), packed)));
        let lie = (.59 * shelf + lowHem * .59 + seamTrap + .56 * fold + cuff * .38)
            * max(keep, saturate(fold + seamTrap + cuff * .7)) + .42 * packed
            // Cloth that lay on the slope has snow rubbed into all of it, not only its folds.
            + select(.12, .62, cloth) * packed * smoothstep(.35, .95, t.contact);
        let want = saturate(load * lie * 1.18) * taut;
        let crumbly = .34 * driftCell + .26 * lumps + .15 * grit + .14 * ridges + .11 * flecks;
        let powdery = .52 * driftCell + .30 * lumps + .18 * fine;
        let level = mix(crumbly, powdery, close) - (.73 - .365 * want);
        let width = .022 + min(.145, 11. * pixel) + .075 * close;
        let bank = smoothstep(-width, width + .048, level) * smoothstep(.03, .50, want);
        // Grains that stick in the weave beyond the compacted patch.
        // Close by it is a thin film that lets the cloth show through, thick
        // in the drifts and bare between them.
        let coarse = smoothstep(.55, .73, .18 * lumps + .32 * grit + .5 * flecks);
        let drifts = smoothstep(.40, .74, .56 * driftCell + .44 * lumps + .14 * (fine - .5));
        let sifted = drifts * (.30 + .42 * fine);
        let scattered = mix(coarse, sifted, close);
        // Beyond the last visible crumb keep a thin, patchy dusting.
        // Otherwise every grain shrinks to the mean before thresholding.
        let powder = smoothstep(.36, .67, .6 * driftCell + .4 * lumps);
        let dust = mix(.13 * powder, .86 * scattered, crumbs) * smoothstep(.025, .30, want);
        snow = saturate(max(bank * (.87 + .12 * grit), dust));
        thick = bank * (.36 + .64 * smoothstep(.0, .19, level)) + .25 * dust;
        snowBlend = saturate(.98 * bank + .7 * dust);
        gran = (vec3f(flecks, ridges, grit) - .5) * .44;
    }
    // Differentiate the actual relief, in metres. Limit the resulting
    // slope at a silhouette after converting it to physical units.
    let depth = thick * select(.0036, .0063, top);
    let tx = dpdx(depth);
    let ty = dpdy(depth);
    var snowN = n;
    var snowLight = vec3f(1.);
    if snowBlend > .001 {
        let r1 = cross(dy, flat_n);
        let r2 = cross(flat_n, dx);
        let det = dot(dx, r1);
        let slope = (r1 * tx + r2 * ty) * sign(det) / max(abs(det), 1e-12);
        let bevel = slope * min(1., .66 / max(length(slope), 1e-4));
        snowN = normalize(mix(n, normalize(flat_n - bevel + gran), snowBlend));
        // Even a shaded bank has a bright upper rim and a cool, occluded
        // lower edge. The darkest grains are where they touch the fabric.
        let edgeShade = saturate(length(bevel) * 1.3 - (snowN.y - flat_n.y));
        let shelter = saturate(.63 * edgeShade + .48 * (1. - thick));
        snowLight = mix(vec3f(1.14, 1.125, 1.1), vec3f(.59, .72, .84), shelter);
        dye *= 1. - .18 * edgeShade * snowBlend;
    }
    // Only fresh snow is as white as that: white plastic keeps its shape.
    let bright = max(dye.x, max(dye.y, dye.z));
    dye *= 1. - .24 * bright * bright * bright;
    gloss *= 1. - snow;

    let sun = frame.sun.xyz;
    // Lids and the wings of a nose are too fine for the map of shadows and only get spots.
    let past = select(0., .012 * smoothstep(.66, .84, open), weave == SKIN || weave == EYE);
    var lit = sunlight(t.p + sun * past, flat_n);
    if weave == SKIN {
        // Beside the nose, where they lie, half of the light comes from farther out.
        let beside = smoothstep(.036, .028, abs(t.cloth.x)) * smoothstep(.042, .034, abs(t.cloth.y - .060));
        if beside > 0. {
            lit = mix(lit, sunlight(t.p + sun * .032, flat_n), .7 * beside);
        }
    }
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
    // An eye lies deep between the lids, or its white is as bright as snow in the shade.
    var fill = mix(sky + bounce, iblFill, .45) * shut * select(vec3f(1.), vec3f(.80, .72, .60), weave == EYE);
    if cloth || weave == LEATHER {
        // Snow lights the undersides, but the open sky above the shadow
        // side is brighter. Let that light describe the rolls in the shade.
        fill *= .74 + .65 * skyOn(n);
    }
    if flesh > 0. {
        // Light that gets into a hollow has gone through skin.
        fill *= mix(vec3f(1.), vec3f(1.12, 1.01, .90) * pow(vec3f(max(shut, .05)), vec3f(-.22, .08, .14)), flesh);
        // In the shade the light comes from everywhere: what turns away is what gives a nose
        // and a cheek their shape.
        fill *= mix(1., .66 + .40 * ndv, flesh);
    }
    if weave == HAIR {
        // Light that comes through hair is warm. The blue of the sky makes blond grey-green.
        fill *= mix(vec3f(1.30, .98, .72), vec3f(1.), flesh);
    }
    let half = normalize(sun + v);
    let ndh = saturate(dot(n, half));

    if weave == MIRROR {
        // Lens: the world in the colour of its coating, dark behind it.
        let r = reflect(-v, n);
        let glass = .36 + .64 * pow(1. - ndv, 3.);
        // The coating turns toward its complement at a slant.
        let coat = mix(m.main, m.second + vec3f(.10, .02, .16), .55 * pow(1. - ndv, 1.5));
        // Some of the light comes back from the front of the glass, in its own colour.
        var seen = mirrored(r, pixel) * mix(coat * 1.5 + .02, vec3f(1.), .03 + .97 * pow(1. - ndv, 4.));
        // The sun spot on the curved lens is about 4 mm wide. As it
        // shrinks, spread its energy over the pixel instead of flashing.
        let aligned = saturate(dot(r, sun));
        let exponent = max(9., 900. / (1. + 25000. * pixel * pixel));
        let glare = pow(aligned, exponent) * (14. * (exponent + 1.) / 901.) + pow(aligned, 60.) * .55;
        seen += frame.direct.rgb * glare * lit * mix(vec3f(1.), coat, .3) + lampLight * .85;
        var c = m.main * .10 * (fill + frame.direct.rgb * saturate(ndl) * lit + lampLight) + seen * glass * (.55 + .45 * open) * 1.45;
        if snow > 0. {
            c = mix(c, snowLight * clinging(snowN, v, t.bind, lit, open * svf, thick, crystals) + vec3f(.88, .94, 1.) * lampLight * .6, snow);
        }
        return Shade(vec4f(air(t.p, c), 0.), veil(t, outside));
    }

    // Pile and folds let a little sun around the edge; technical shell stays crisp.
    var wrap = mix(.08, .50, flesh);
    if weave == FLEECE {
        wrap = .34;
    } else if weave == KNIT {
        wrap = .26;
    }
    let contact = select(1., mix(1., open, .50), cloth || weave == LEATHER);
    let key = frame.direct.rgb * 1.2 * saturate((ndl + wrap) / (1. + wrap)) * lit * mix(1., hollow, .55) * contact;
    var c = dye * (fill + key + lampLight);
    if flesh > 0. {
        // The sun reaches into no hollow, and blood under the skin warms the edge of its shadow.
        c = dye * (fill + key * mix(1., open, .6 * flesh) + lampLight);
        c += flesh * dye * vec3f(.34, .08, .03) * frame.direct.rgb * mix(.35, 1., lit) * saturate(.55 - abs(ndl - .05));
    }
    // Roughness-attenuated Fresnel prevents bright white grazing hotspots on
    // cloth and matte gear in low sun.
    let metal = m.metal;
    let tight = exp2(2. + 8.5 * gloss);
    let tint = mix(vec3f(.038), dye, metal);
    let max_f = mix(tint + (1. - tint) * gloss * gloss * .38, vec3f(1.), metal);
    let fresnel = tint + (max_f - tint) * pow(1. - saturate(dot(half, v)), 5.);
    let norm = mix(.052, .105, gloss);
    var spark = pow(ndh, tight) * (tight + 2.) * norm * saturate(ndl) * lit * mix(.65, 1., hollow);
    if metal > .25 {
        let flow = normalize(dx * ay.x - dy * ax.x + n * 1e-12);
        let along = normalize(flow - n * dot(flow, n) + n * 1e-9);
        let aniso = sqrt(max(0., 1. - pow(dot(along, half), 2.)));
        let brushed = (.72 * pow(aniso, mix(14., 42., gloss)) + .28 * pow(ndh, tight * .5)) * (5. + 15. * gloss) * .11 * saturate(ndl + .1) * lit;
        spark = mix(spark, brushed, metal);
    }
    if weave == HAIR {
        // Muted natural keratin highlight band across strands without saturating yellow.
        let along = normalize(cross(cross(vec3f(0., 1., 0.), n) + vec3f(1e-3), n));
        let s = sqrt(max(0., 1. - pow(dot(along, half), 2.)));
        spark = (.34 * pow(s, 32.) + .16 * pow(s, 8.)) * saturate(ndl + .25) * lit * m.gloss * 1.3 * (1. - flesh);
        // Light hair is bright enough without: a white sheen on it takes its colour away.
        let pale = saturate(dot(dye, vec3f(.299, .587, .114)) * 3.);
        c += frame.direct.rgb * spark * mix(mix(vec3f(.32), dye * 1.15, .40), dye * .8, pale);
    } else {
        c += min(frame.direct.rgb * fresnel * spark, vec3f(5.));
        let hard_surface = weave == 0u || metal > .25;
        let smooth_ = select(0., smoothstep(.30, .72, gloss) * mix(.84, 1., metal), hard_surface);
        if smooth_ > 0. {
            let r = reflect(-v, n);
            let edge = tint + (max_f - tint) * pow(1. - ndv, 5.) * .75;
            let rough = max(.20, (1. - gloss) * mix(.86, .68, metal));
            c = c * (1. - metal * .85) + (around(r, rough) + lampLight * .40) * edge * smooth_ * shut;
        }
    }
    if weave == EYE {
        // A single soft reflection of the sky, smaller than the pupil.
        let glint = inside(.00077 - length(t.cloth - vec2f(.0017, .0018)), w + .0007);
        c += vec3f(.58, .65, .78) * glint * (.35 + .70 * lit) * svf;
    }
    if weave == SHELL || weave == LEATHER {
        // A broad reflection of the sky on the coated fibres. Grazing
        // highlights follow the folded normal, even in the skier's shadow.
        let rim = 1. - ndv;
        let facing = .5 + .5 * reflect(-v, n).y;
        c += fill * (.009 + rim * rim * (.034 + .072 * facing));
    }
    if cloth {
        // At a backlit edge the thin raised fibres pass a little sunlight.
        let through = saturate(-dot(sun, v)) * saturate(.48 - ndl);
        let edge = pow(1. - ndv, 2.5) * through * shut * lit;
        c += frame.direct.rgb * edge * (dye * .34 + m.sheen * .32);
    }
    // Restrained grazing pile sheen on wool and fleece without glowing rims.
    let fuzz_exp = select(3.2, 2.4, weave == KNIT || weave == FLEECE);
    let fuzz = m.sheen * pow(1. - ndv, fuzz_exp);
    c += mix(dye, vec3f(.58, .72, .94), .32) * fuzz * (fill + .30 * frame.direct.rgb * lit * saturate(ndl + .4) + .25 * lampLight);
    if snow > 0. {
        c = mix(c, snowLight * clinging(snowN, v, t.bind, lit, open * svf, thick, crystals) + vec3f(.88, .94, 1.) * lampLight * .6, snow);
    }
    return Shade(vec4f(air(t.p, c), 0.), veil(t, outside));
}
