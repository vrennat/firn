@group(0) @binding(1) var base: texture_2d_array<f32>;
@group(0) @binding(2) var material: texture_2d_array<f32>;
// What skiers dug and piled up around the viewer. 5 cm cells hold the height
// change and the loose snow, 20 cm ones the height change and the stain. The
// archive holds the stain past the last ring. See trails.rs.
@group(0) @binding(3) var cells: texture_2d<f32>;
@group(0) @binding(4) var archive: texture_2d<f32>;
@group(0) @binding(5) var imprints: texture_2d<f32>;
@group(0) @binding(8) var blocks: texture_2d<f32>;
// The tracks as lines of a few centimetres, from 2.5 cm texels near the viewer
// to 40 cm far away. See grooves.rs.
@group(0) @binding(9) var lines: texture_2d_array<f32>;

// Sides of these maps, m, and how far from the middle they are good.
const CELLS=153.6;
const BLOCKS=614.4;
const ARCHIVE=4096.;
// Allow 1.5 pages for snapping and scrolling and half a page for bilinear
// filtering at the last mip. Even the farthest clip vertex is within 1.6 km.
const ARCHIVE_REACH=1800.;

fn detail(p: vec2f) -> vec4f {
    let d = textureSampleLevel(imprints, bilinear, p / frame.grooves.z, 0);
    let depth = d.x * d.x * .38;
    let rim = d.y * .027 * (1. - smoothstep(.0, .01, depth));
    let line = .76 * smoothstep(.79, .97, d.z);
    // Keep the full contact depth for the ribbon on the trench floor.
    // The cells already carry the cut. Its small-scale relief must never
    // drop a ski or a pole's entire depth in a single imprint texel.
    let polish = mix(line, d.z, smoothstep(.006,.020,depth)) * (1. - .80*smoothstep(.015,.07,depth));
    return vec4f(rim - min(depth,.006), polish, rim, depth);
}

// Smooth grazing-angle taps so 12.5 mm carved edges do not shimmer when a pixel
// covers more than one imprint texel.
fn detail_filtered(p: vec2f, footprint: f32) -> vec4f {
    let c = detail(p);
    if footprint <= frame.grooves.w * 1.3 {
        return c;
    }
    let r = min(footprint * 0.42, 0.075);
    let t = vec2f(r * 0.866, r * 0.5);
    let s = detail(p + t) + detail(p - t) + detail(p + vec2f(-t.y, t.x)) + detail(p - vec2f(-t.y, t.x));
    let k = smoothstep(frame.grooves.w * 1.3, frame.grooves.w * 5.0, footprint) * 0.7;
    return mix(c, s * 0.25, k);
}

// White shavings beside a scratch in ice, 0 to 1: where the polish of the map is
// too low to darken anything.
fn frost(p: vec2f, footprint: f32) -> f32 {
    let polish = textureSampleLevel(imprints, bilinear, p / frame.grooves.z, 0).z;
    let grit = smoothstep(.25, .6, field(p * 23.).x * .6 + field(p * 71.).y * .4);
    let shavings = mix(grit, .6, smoothstep(.006, .03, footprint));
    return smoothstep(.2, .6, polish) * (1. - .8 * smoothstep(.72, .8, polish)) * shavings;
}

fn weight(p: vec2f) -> f32 {
    // The map snaps every 80 cm, six metres ahead of the eye. Fade by
    // distance to the moving viewer, reserving the outer texels for wrap.
    let r = abs(p - frame.grooves.xy);
    let safe = 1. - smoothstep(16., 18.6, max(r.x, r.y));
    let near = 1. - smoothstep(8., 18., length(p - frame.eye.xz));
    let fade = near * safe;
    if fade <= 0. {return 0.;}
    return fade * textureSampleLevel(imprints, bilinear, p / frame.grooves.z, 0).w;
}

struct Tile {
    @invariant @builtin(position) pos: vec4f,
    @location(0) p: vec3f,
    @location(1) normal: vec3f,
    @location(2) a: vec4f,
    @location(3) b: vec4f,
    // Grain size and the slope before anyone skied it.
    @location(4) ground: vec3f,
    @location(5) combing: vec3f,
    @location(6) blockedSky: f32,
}

// The snow at a point as skiers left it.
struct Dug {
    height: f32,
    loose: f32,
    slope: vec2f,
}

fn mass(p: vec2f) -> vec2f {
    return textureSampleLevel(cells, bilinear, p / CELLS, 0.).xy;
}

fn block(p: vec2f) -> vec2f {
    return textureSampleLevel(blocks, bilinear, p / BLOCKS, 0.).xy;
}

// Mean and slope over a tent two cells wide. A ski either presses a cell or
// misses it, and anything narrower would show the grid on every wall.
fn tent(p: vec2f, wide: bool) -> Dug {
    let u = select(.025, .1, wide);
    var c: array<vec2f, 4>;
    for (var i = 0; i < 4; i++) {
        let q = p + u * vec2f(f32(i & 1) * 2. - 1., f32(i >> 1u) * 2. - 1.);
        c[i] = select(mass(q), vec2f(block(q).x, 0.), wide);
    }
    let mean = (c[0] + c[1] + c[2] + c[3]) * .25;
    let slope = vec2f(c[1].x + c[3].x - c[0].x - c[2].x, c[2].x + c[3].x - c[0].x - c[1].x) / (4. * u);
    return Dug(mean.x, mean.y, slope);
}

// How much this is a trench in soft snow and not a mark on firm, 0 to 1.
fn trench(d: Dug) -> f32 {
    return smoothstep(.012, .052, max(d.loose, d.loose - d.height));
}

// Two sets of rounded lobes in the settled snow. The first two
// components give the tilt, the third the height within the fan.
fn fanRelief(p: vec2f) -> vec3f {
    let axes = mat2x2f(1.26,-.74,.74,1.26);
    let a = fract(axes*p) - .5;
    let b = fract(2.13*p + .28) - .5;
    let u = saturate(1.-4.*dot(a,a));
    let v = saturate(1.-4.*dot(b,b));
    return vec3f(transpose(axes)*a*u + 1.18*b*v, u*u+.62*v*v);
}

// Height change and trench for a vertex of ring `l`, averaged over about as
// much ground as the vertex stands for.
fn fineDent(p: vec2f, l: i32) -> vec2f {
    if l == 0 {
        let m = tent(p, false);
        return vec2f(m.height, trench(m));
    }
    // A ski is only about 10 cm wide. Once a vertex stands for more
    // than that, a full-depth displacement aliases into a row of teeth.
    // Low-pass the geometry before the rings morph. The fragment shader
    // still sees the full depth, lips and normals of the original cut.
    if l == 1 {
        let u = vec2f(.04, .04);
        let v = vec2f(u.x, -u.y);
        let m = .25 * (mass(p + u) + mass(p - u) + mass(p + v) + mass(p - v));
        return vec2f(.58 * m.x, trench(Dug(m.x, m.y, vec2f(0.))));
    }
    if l > 2 {return vec2f(0.);}
    let m = tent(p, true);
    return vec2f(.12 * m.height, trench(m));
}

// How far the 5 cm map of the tracks has given way to the 20 cm one. After a cut, while
// old tracks come back to it, that begins close to the skis.
fn coarse(p: vec2f) -> f32 {
    let r = abs(p - frame.relief.xy);
    return smoothstep(frame.air.z, frame.air.w, max(r.x, r.y));
}

fn dent(p: vec2f, l: i32) -> vec2f {
    let fine = fineDent(p, l);
    // The two finest rings end 6 m from the skis.
    if l > 1 || frame.air.z >= 20. {return fine;}
    return mix(fine, fineDent(p, 2), coarse(p));
}

// Clear the grid vertices that carry the base, out to the rocker
// at both ends. Leave the physical snow untouched once a ski passes.
// Extrapolate along the local slope outside the base and keep the lateral
// apron to one grid cell so SSAO never shades a wide trench beside the ski.
// See render/contact.rs for the camera-relative sections.
fn partSnow(p: vec3f, spacing: f32, slope: vec2f, relief: f32, powder: f32) -> vec2f {
    var y = p.y;
    var blockedSky = 0.;
    for (var i = 0; i < 2; i++) {
        let base = frame.skiContacts[i][0];
        let d = p.xz - base.xz;
        if base.w <= 0. || dot(d, d) > 1.96 { continue; }
        let axis = frame.skiContacts[i][1];
        let left = vec2f(axis.y, -axis.x);
        let s = (dot(d, axis.xy) - axis.z) * axis.w;
        // Snow stays pressed down under the curled tail. Carry the last
        // full-width section along the slope to the end of the ski.
        let clampedS = clamp(s, 1., 32.);
        let alongOut = (s - clampedS) / axis.w;
        let beyond = max(0., max(-s, s - 32.)) / axis.w;
        let across = dot(d, left);
        let diag = abs(axis.x) + abs(axis.y);
        let gridSpan = diag * spacing;
        // Ease back into a cut behind the tail without extending the
        // clearance into untouched snow or past the shovel.
        let cut = smoothstep(.008, .055, -relief);
        let trail = select(0., .23 * cut, s < 0.);
        if beyond > 1.25 * gridSpan + .06 + trail || abs(across) > .24 + 1.25 * gridSpan { continue; }
        let j = clamp(i32(s), 1, 31);
        let row = mix(frame.skiContacts[i][2 + j], frame.skiContacts[i][3 + j], saturate(s - f32(j)));
        let off = across - row.x;
        let clampedOff = clamp(off, -row.z, row.z);
        let acrossOut = off - clampedOff;
        let outside = axis.xy * alongOut + left * acrossOut;
        let surface = base.y + row.y + row.w * clampedOff + dot(outside, slope) - .005;
        let rimAcross = abs(off) - row.z;
        // The ski still screens the sky as cloud takes away the sun's
        // shadow. Let light in as it lifts. Keep the soft pools under
        // the curled ends and binding, with little along the sidecut.
        let end = 1. - smoothstep(1., 5., min(s, 32. - s));
        let boot = 1. - smoothstep(1., 4., abs(s - 15.));
        let gap = surface + .005 - p.y;
        let close = 1. - smoothstep(.03, .13, gap);
        let rim = vec2f(max(0., rimAcross + .015), beyond);
        let cover = 1. - smoothstep(0., .085, length(rim));
        blockedSky = max(blockedSky, close * cover * (.10 + .49 * end + .24 * boot));
        // Include full rolled-edge depth and thrown berm height over the base so a
        // wide edged ski in deep powder never hits the centerline `base.w` ceiling.
        let overBase = 1. - smoothstep(0., 1.2 * gridSpan, max(0., rimAcross));
        let maxDrop = base.w + (abs(row.w) * row.z + .12) * overBase;
        let drop = clamp(p.y - surface, 0., maxDrop);
        if drop <= 0. { continue; }
        let shallowK = smoothstep(.008, .030, drop);
        let deepK = smoothstep(.055, .145, drop);
        // Sub-centimetre reach on hardpack piste, one half-cell at float depth (no
        // wide SSAO valley), and a full straddling cell in deep powder trenches.
        let flatAcross = (.18 + .30 * shallowK + .68 * deepK) * gridSpan;
        let rampAcross = (.18 + .14 * shallowK + .35 * deepK) * spacing + .010 + .022 * deepK;
        // A steep wall that fits in one grid step shows each diagonal
        // of the mesh. Spread that shoulder either side of its midpoint.
        let soften = deepK * min(spacing, .05) * powder;
        let wAcross = 1. - smoothstep(flatAcross - soften, flatAcross + rampAcross + soften, rimAcross);
        let isTip = s > 16.;
        let flatEnd = select((.45 + .40 * deepK) * gridSpan, (.72 + .30 * deepK) * gridSpan, isTip);
        let rampEnd = select(.22 * spacing + .010, .40 * spacing + .018, isTip);
        let wEnd = 1. - smoothstep(flatEnd, flatEnd + rampEnd + trail, beyond);
        // Taper the extra width at a tail into the narrower cut. The cells
        // under the base still need full clearance as the grid moves by.
        let tail = 1. - smoothstep(-.8 * gridSpan, 2.4 * gridSpan, s / axis.w);
        let apron = smoothstep(.36 * gridSpan, 1.08 * gridSpan, rimAcross);
        // In an existing powder cut let the walls meet the submerged
        // edges behind the boot. Keep the centre clear and leave the
        // full margin where a cell can span most of the ski. The cap
        // in base.w is .08 + 1.45 * sinkage (see contact.rs).
        let pressed = powder * cut * smoothstep(.115, .17, base.w);
        let rear = smoothstep(1., 5., s) * (1. - smoothstep(9., 16., s));
        let resolved = smoothstep(.64, 1.04, row.z / gridSpan);
        let bank = smoothstep(-.65 * gridSpan, .35 * gridSpan, rimAcross);
        let settle = min(drop, .004 + .022 * bank) * pressed * rear * resolved;
        y = min(y, p.y - wAcross * wEnd * (1. - tail * apron) * (drop - settle));
    }
    return vec2f(y, blockedSky * veiled());
}

// Distance across the nearest grooming pass and the direction in which
// it increases. Measure from a fixed endpoint so the ribs meet around
// the outside of a bend, even when the camera crosses the join.
fn corduroy(p: vec2f) -> vec3f {
    if frame.groom.y == 0. {return vec3f(p.x, 1., 0.);}
    var result = vec3f(75., 0., 0.);
    var best = 75. * 75.;
    let delta = p - frame.eye.xz;
    let count = select(16u, u32(frame.groom.x), dot(delta,delta) <= 144.);
    for (var i = 0u; i < count; i++) {
        let span = frame.passes[i];
        let len2 = dot(span.zw, span.zw);
        if len2 == 0. {break;}
        let a = p - span.xy;
        let off = a - span.zw * saturate(dot(a,span.zw) / len2);
        let d2 = dot(off,off);
        if d2 < best {
            best = d2;
            let side = vec2f(span.w, -span.z) * inverseSqrt(len2);
            let d = sqrt(d2) * select(-1.,1.,dot(a,side) >= 0.);
            result = vec3f(d, side);
            if d2 > .000001 {result = vec3f(d, off / d);}
        }
    }
    return result;
}

@vertex fn land(@builtin(vertex_index) i: u32, @builtin(instance_index) layer: u32) -> Tile {return terrainVertex(i,layer);}

// Depth and shadow passes. The visible pass only draws where it meets this
// depth, so both must land on the very same points: any difference between them
// shows as black holes on steep walls. The compiler drops the unused shading.
@vertex fn land_depth(@builtin(vertex_index) i: u32, @builtin(instance_index) layer: u32) -> @invariant @builtin(position) vec4f {
    return terrainVertex(i, layer).pos;
}
// The bare land at `w` on the 6.4 m grid, above the eye.
fn broadLand(w: vec2f) -> f32 {
    let level = frame.levels[7];
    let at = (w - .025) / level.z;
    let i = vec2i(floor(at));
    let t = at - vec2f(i);
    let a = mix(textureLoad(base, i & vec2i(127), 7, 0).x, textureLoad(base, (i + vec2i(1, 0)) & vec2i(127), 7, 0).x, t.x);
    let b = mix(textureLoad(base, (i + vec2i(0, 1)) & vec2i(127), 7, 0).x, textureLoad(base, (i + 1) & vec2i(127), 7, 0).x, t.x);
    return mix(a, b, t.y) + level.w;
}
// The shadow maps hold the land only around the eye, and the shadow of a ridge cut off
// there would travel over the snow with the skier. The baked map has the long shadows
// of the land whole. So lower whatever throws one longer than `LONG` metres, and leave
// the lips, banks and tracks that are too fine for the baked map.
const LONG = 6.;
@vertex fn land_cast(@builtin(vertex_index) i: u32, @builtin(instance_index) layer: u32) -> @builtin(position) vec4f {
    let tile = terrainVertex(i, layer);
    let flat = length(frame.sun.xz);
    if frame.baked.z == 0. || flat < .01 {return tile.pos;}
    let w = tile.p.xz + frame.eye.xz;
    var over = tile.p.y - LONG * frame.sun.y / flat - broadLand(w - frame.sun.xz / flat * LONG);
    // A low ray can clear a second drop beyond the first shoulder.
    // Check a valley floor twelve grid cells away, still inside level 7
    // even for the widest ring drawn into the shadow maps. Keep the
    // short shadows around the skier and blend across ring boundaries.
    if frame.sun.y < .30 * flat && distance(w, frame.clipCentre) > 12. {
        let ray = frame.sun.xyz / flat;
        let reach = 12. * frame.levels[7].z;
        let drop = tile.p.y - reach * ray.y - broadLand(w - ray.xz * reach);
        let away = smoothstep(12., 17., length(w - frame.clipCentre));
        over = max(over, drop * away * (1. - smoothstep(.18, .30, ray.y)));
    }
    return onScreen(tile.p - vec3f(0., 3. * max(over, 0.), 0.));
}
fn terrainVertex(i:u32,layer:u32)->Tile{
    let l = i32(layer);
    let origin = frame.levels[l];
    let local = vec2i(vec2u(i%128u, i / 128u)) - 60;
    let cell = vec2i(origin.xy) + local;
    // Only the cache snaps. A step of two cells in the blend itself
    // can lift a cliff edge by metres. The cache origin rounds down
    // by less than two cells, so finish before the closest seam at 58.
    let offset = abs(vec2f(cell) * origin.z + .025 - frame.clipCentre);
    let edge = max(offset.x, offset.y);
    let morph = select(smoothstep(43. * origin.z, 57. * origin.z, edge), 0., l == 9);
    let parent = cell>>vec2u(1);
    let uv = cell&vec2i(127);
    let here = textureLoad(base, uv, l, 0);
    let coarse = min(9, l + 1);
    let next = textureLoad(base, parent&vec2i(127), coarse, 0);
    var data = mix(here, next, morph);
    let xz = mix(vec2f(cell), vec2f(parent * 2), morph) * origin.z + 0.025;
    var made = dent(xz, l);
    // Exactly what the next ring draws, or the seam between them opens.
    if morph > 0. {made = mix(made, dent(xz, l + 1), morph);}
    let deep = made.y;
    // The kind of snow goes over to the next ring as the shape does. Samples just outside
    // the slivers at the seam would otherwise make up snow that is nowhere, dot by dot.
    let far = parent & vec2i(127);
    let a = mix(textureLoad(material, uv, l * 2, 0), textureLoad(material, far, coarse * 2, 0), morph);
    // Let raised heaps carry their own relief where they cover
    // the finer imprints. The coarse map excludes narrow ski rims.
    var fan = 0.;
    var wide = 0.;
    if made.x > 0. && a.x > 0. {
        wide = max(0.,block(xz).x);
        // As the grid morphs, a narrow lip can pass through zero while
        // the wider heap is still there. Ease it in over the first 4 mm.
        fan = smoothstep(0.,.004,made.x)*a.x*smoothstep(.002,.012,wide)*select(1.,1.-morph,l==2);
    }
    // The imprint is a hand wide and knows nothing of the walls, so in a deep
    // trench the cells give the shape and the imprint only its finer lines.
    let blend = weight(xz) * (1. - deep) * (1. - fan);
    // A two-centimetre carve aliases badly on a 5–20 cm vertex grid.
    // Band-limit displacement alone. The fragment normal, gloss and
    // cavity keep the entire 12.5 mm profile, including on Medium.
    var displacement=0.;
    if blend>0. {
        let localCut = detail(xz);
        // Match the parent footprint exactly on the outer seam.
        let spacing=origin.z*(1.+morph);
        let u=vec2f(spacing*.52,0.);
        let crossCut=detail(xz+u)+detail(xz-u)+detail(xz+u.yx)+detail(xz-u.yx);
        let corners=detail(xz+u+u.yx)+detail(xz+u-u.yx)+detail(xz-u+u.yx)+detail(xz-u-u.yx);
        let avg=(localCut*4.+crossCut*2.+corners)/16.;
        let broad=smoothstep(.010,.037,avg.w);
        displacement=mix(.07,.52,broad)*avg.x*min(1.,.060/spacing);
    }
    // Keep the full relief at the boots. Beyond them a grazing view
    // magnifies each step in the walls. Use the same continuous falloff
    // for both sides of a ring boundary, leaving the stored snow alone.
    // The cache steps two cells at a time. Centre the falloff on the
    // moving skis just like the ring blend above.
    let reliefScale = 1. - .72 * smoothstep(1., 4., length(xz - frame.clipCentre));
    var height = mix(made.x * reliefScale, displacement, blend);
    if fan > 0. {
        let rise = wide + min(.105,wide*2.4)*fanRelief(xz).z;
        height = mix(height, max(height,rise),fan);
    }
    var altitude = mix(here.x + origin.w, next.x + frame.levels[coarse].w, morph);
    // Match rhythm/swell.rs on every ring, including the depth prepass.
    if frame.landing.z != 0. {
        let offset = xz - frame.landing.xy;
        let q = min(1., dot(offset, offset) * frame.landing.w);
        let u = 1. - q;
        let a = frame.landing.z * u * u;
        altitude += a * u * (1. + 3. * q);
        let grade = -24. * a * q * frame.landing.w * offset;
        data.y += grade.x;
        data.z += grade.y;
    }
    // The last grid snaps by 51.2 m. Follow the eye like rangeVertex,
    // or the join can drop a whole strip of mountainside in one frame.
    // Finish before even the near edge (1536 m less snap and eye offset).
    let skirt=select(0.,150.*smoothstep(1254.,1460.,rangeRadius(xz)),l==9);
    var p = vec3f(xz.x - frame.eye.x, altitude + height-skirt, xz.y - frame.eye.z);
    var blockedSky = 0.;
    if l<=2 && (frame.skiContacts[0][0].w>0. || frame.skiContacts[1][0].w>0.) {
        let spacing=origin.z*(1.+morph);
        let contact=partSnow(p,spacing,data.yz,height,a.x);
        p.y=mix(contact.x,p.y,smoothstep(.11,.20,spacing));
        blockedSky=contact.y*(1.-smoothstep(.05,.10,spacing));
    }
    let b = mix(textureLoad(material, uv, l * 2 + 1, 0), textureLoad(material, far, coarse * 2 + 1, 0), morph);
    var combing = vec3f(0.);
    if a.y > 0. && l <= 6 {combing = corduroy(xz);}
    return Tile(onScreen(p), p, normalize(vec3f(-data.y, 1, -data.z)), a, b, data.wyz, combing, blockedSky);
}

// Seam-free microfacet glint on one 2D projection plane.
fn crystalPlane(plane: vec2f, n: vec3f, v: vec3f, sun: vec3f, pixel: f32, scale: f32, density: f32, radius: f32, isXZ: bool, useXY: bool) -> f32 {
    let q = plane * scale;
    let cell = floor(q);
    let h = hash(cell);
    if h < 1. - density { return 0.; }
    let halfVec = normalize(v + sun);
    let angle = dot(halfVec, vec3f(h - .5, .42, hash(cell - 35.) - .5));
    let glow = smoothstep(.80, 1., cos(angle * 28. + h * 96.));
    if glow == 0. { return 0.; }
    let uv = fract(q);
    let dxz = (uv - .22 - .56 * vec2f(hash(cell + 31.), hash(cell - 58.))) / scale;
    let delta = select(
        select(vec3f(0., dxz.y, dxz.x), vec3f(dxz.x, dxz.y, 0.), useXY),
        vec3f(dxz.x, -dot(n.xz, dxz) / max(.25, n.y), dxz.y),
        isXZ
    );
    let screen = delta - dot(delta, v) * v;
    let r = abs(vec2f(dot(screen, normalize(frame.inverse[0].xyz)), dot(screen, normalize(frame.inverse[1].xyz)))) / max(.00001, pixel);
    let core = exp(-dot(r, r) * 1.8 / (radius * radius));
    let rays = .26 * smoothstep(.972, 1., h) * exp(-min(r.x, r.y) * 2.6 - max(r.x, r.y) * .45);
    let edge = max(abs(uv.x - .5), abs(uv.y - .5));
    return (core + rays) * glow * (1. - smoothstep(.34, .50, edge));
}

// Smoothly blends horizontal XZ and wall XY/ZY projections across 45 deg slopes
// to eliminate axis-switching seams while staying fast.
fn crystals(w: vec3f, n: vec3f, v: vec3f, sun: vec3f, pixel: f32, scale: f32, density: f32, radius: f32) -> f32 {
    let footprint = pixel * scale / max(.08, dot(n, v));
    if footprint >= .19 || density <= 0. { return 0.; }
    let fade = 1. - smoothstep(.06, .19, footprint);
    let flatW = smoothstep(.55, .80, abs(n.y));
    var g = 0.;
    if flatW > .01 {
        g = max(g, crystalPlane(w.xz, n, v, sun, pixel, scale, density, radius, true, false) * flatW);
    }
    if flatW < .99 {
        let useXY = abs(n.z) >= abs(n.x);
        let wallPlane = select(w.zy, w.xy, useXY);
        g = max(g, crystalPlane(wallPlane, n, v, sun, pixel, scale, density, radius, false, useXY) * (1. - flatW));
    }
    return g * fade;
}

// Broken snow lies in soft crumbs a few centimetres across. Include elevation
// in the projection so steep trench and crater walls do not stretch them.
fn crumbs(w:vec3f)->vec3f{
    // At a metre of fall per metre across a rut, projecting both
    // scales along the same diagonal can stretch a dot into a streak.
    let a = vec2f(.8 * w.x + .6 * w.z, .8 * w.z - .6 * w.x) + w.y * vec2f(.23, -.31);
    let b = w.xz + w.y * vec2f(-.36, .23);
    return (field(a * 17.).xyz - .5) + .7 * (field(b * 43. + 9.).xyz - .5);
}

// Rounded chunks on the loose side of a cut. Take the gradient in the
// snow's frame, so the lit and shaded sides exchange places with the sun.
// The third component is local occlusion where two clods meet.
fn flakePile(p: vec2f, across: vec2f) -> vec3f {
    let axis = mat2x2f(across, vec2f(-across.y, across.x));
    let q = axis * p;
    let a = field(q).z;
    let b = field(q + vec2f(.12, 0.)).z;
    let c = field(q + vec2f(0., .12)).z;
    let h = smoothstep(vec3f(.24), vec3f(.80), vec3f(a,b,c));
    let fall = transpose(axis) * (h.xx - h.yz) / length(across);
    return vec3f(fall * 1.52, h.x - .52);
}

// The ground one pixel covers. At a flat angle it is long and thin: maps are
// read as sharp as it is thin, a few times along its length.
struct Foot {
    thin: f32,
    long: vec2f,
    length: f32,
}

// How many samples cover the length of the pixel, `gap` apart.
fn samples(f: Foot, gap: f32) -> f32 {
    return clamp(ceil(f.length / gap), 1., 8.);
}

// Where sample `i` of `n` lies. They also step over the width of the pixel, or
// a line that crosses the view would jump from row to row.
fn spread(p: vec2f, f: Foot, i: f32, n: f32) -> vec2f {
    let across = vec2f(-f.long.y, f.long.x) * (f.thin / f.length);
    return p + f.long * ((i + .5) / n - .5) + across * (fract((i + .5) * .618) - .5);
}

fn foot(p: vec2f) -> Foot {
    let x = dpdx(p);
    let y = dpdy(p);
    let long = select(y, x, dot(x, x) > dot(y, y));
    let size = max(1e-5, length(long));
    return Foot(clamp(abs(x.x * y.y - x.y * y.x) / size, size * .02, size), long, size);
}

// Coverage includes a one-tile margin around every stamp. A pixel reaching
// farther than that uses the full filter even over an empty centre.
fn hasLine(p: vec2f, layer: i32) -> bool {
    let tile = vec2u(fract(p / frame.lines[layer].z) * 48.) % 48u;
    let pair = frame.lineTiles[layer][tile.y >> 1u];
    let row = pair[(tile.y & 1u) * 2u + (tile.x >> 5u)];
    return (row & (1u << (tile.x & 31u))) != 0u;
}

// The tracks as lines, from the finest map that reaches this far.
fn line(p: vec2f, f: Foot) -> f32 {
    let reach = length(p - frame.eye.xz);
    let out = smoothstep(500., 580., reach);
    if out >= 1. {return 0.;}
    let taps = samples(f, 1.5 * f.thin);
    // Full at half the way to the edge of each map, gone at the edge. Texels
    // are as long as the gap between samples, or a line slips through the gaps
    // and turns to dashes.
    let gap = max(f.thin, f.length / taps * 1.2);
    let level = clamp(log2(max(max(reach / 15., gap / .025), 1.)), 0., 4.);
    let l = min(i32(level), 3);
    let k = smoothstep(.55, 1., level - f32(l));
    if f.length * 48. < frame.lines[l].z && !hasLine(p,l) && (k == 0. || !hasLine(p,l+1)) {
        return 0.;
    }
    var sum = 0.;
    for (var i = 0.; i < taps; i += 1.) {
        let q = spread(p, f, i, taps);
        if k < 1. {sum += (1. - k) * textureSampleLevel(lines, bilinear, q / frame.lines[l].z, l, 0.).x;}
        if k > 0. {sum += k * textureSampleLevel(lines, bilinear, q / frame.lines[l + 1].z, l + 1, 0.).x;}
    }
    return sum / taps * (1. - out);
}

// How much darker old tracks make the hill where their shape no longer shows.
// Averages of averages: with distance a trail gets thinner and fainter.
fn stain(p: vec2f, f: Foot, drawn: f32) -> f32 {
    let r = abs(p - frame.relief.zw);
    let far = max(max(smoothstep(.2, .5, f.thin), smoothstep(1.3, 1.9, f.length)), smoothstep(260., 300., max(r.x, r.y)));
    let taps = samples(f, max(f.thin * 1.5, .2));
    let lod = max(0., log2(max(f.thin, f.length / taps) / .8));
    var sum = 0.;
    for (var i = 0.; i < taps; i += 1.) {
        let q = spread(p, f, i, taps);
        if far < 1. {sum += block(q).y * (1. - far);}
        // A grazing pixel can reach far beyond its centre. Test each tap.
        if far > 0. && all(abs(q - frame.relief.zw) < vec2f(ARCHIVE_REACH)) {
            sum += textureSampleLevel(archive, bilinear, q / ARCHIVE, lod).x * far;
        }
    }
    return max(sum / taps, drawn);
}

// A track lies in the shade of its own walls, so it loses sun more than sky.
// Match the near cavity tint through the crossfade. Increase contrast
// only once the track is distant enough to disappear into the face.
fn stainTint(amount: f32, dist: f32) -> vec3f {
    let bold = mix(.34, 1.8, smoothstep(74., 450., dist));
    return 1. - min(.75, amount * bold) * vec3f(1., .88, .67);
}

// A long cut of half-width w and depth h admits w / sqrt(w*w + h*h)
// of the diffuse sky at its floor. For the reflection at grazing angles
// use the projected wall height h / sqrt(w*w + h*h) instead. Both fade
// as the filtered cut gets shallower. Take a hand's breadth for w.
fn cutSky(p: vec2f, height: f32) -> vec2f {
    if height >= 0. {return vec2f(0.);}
    // Look two coarse cells away for the rim, capped at the original
    // surface. Lowering a whole patch evenly hides no sky.
    let u = vec2f(.4, 0.);
    let x = max(block(p + u).x, block(p - u).x);
    let z = max(block(p + u.yx).x, block(p - u.yx).x);
    let rim = max(x, z);
    let d = max(0., min(rim, 0.) - height) / .10;
    let open = inverseSqrt(1. + d * d);
    return vec2f(1. - open, d * open);
}

// Ice crystals use only the diffuse term.
fn hiddenSky(p: vec2f, height: f32) -> f32 {
    return cutSky(p, height).x;
}

// Shade from the wall towards the sun, past the reach of the sharp shadow map.
fn wallShade(p: vec2f, height: f32, slope: vec2f) -> f32 {
    let flat = max(.05, length(frame.sun.xz));
    let toSun = frame.sun.xz / flat;
    // Cells store changes in height. Measure the ray above the same sloping base.
    let rise = max(0., frame.sun.y / flat - dot(slope, toSun));
    var over = 0.;
    for (var i = 1; i < 4; i++) {
        let d = .13 * f32(i);
        over = max(over, mass(p + toSun * d).x - height - d * rise);
    }
    return 1. - smoothstep(.0, .06, over);
}

// Walk towards the sun through a cut. The two maps hold displacements
// relative to the undisturbed hillside. A grazing ray rises more slowly
// uphill, and may pass through a second bank after crossing the trench.
// Integrate only the part of each interval inside the snow, in metres.
fn snowPath(p: vec2f, slope: vec2f, bank: f32, print: f32) -> f32 {
    let sun = frame.sun.xyz;
    let rise = sun.y - dot(slope, sun.xz);
    let fine = print > .01;
    let broad = bank > .01;
    var h = 0.;
    if broad {h += bank * mass(p).x;}
    if fine {h += print * detail(p).x;}
    // A little under the surface to allow light to scatter back out.
    var cover = .002;
    var path = 0.;
    var step = .007;
    var d = 0.;
    for (var i = 0; i < 8; i++) {
        d += step;
        let q = p + d * sun.xz;
        var next = .002 - h - rise * d;
        if broad {next += bank * mass(q).x;}
        if fine {next += print * detail(q).x;}
        // Fraction below a linearly interpolated surface, smoothed over a
        // millimetre so a ray skimming a crest doesn't flash as it moves.
        let extent = max(.001, abs(cover - next));
        path += step * saturate(.5 + .5 * (cover + next) / extent);
        cover = next;
        step *= 1.46;
    }
    return path;
}

// What wind, sun and frost shaped before anyone skied it.
struct Fresh {
    // Rise per metre along the surface, as a vector in the world.
    tilt: vec3f,
    // Height of the drifts and of the grains, about 0.
    high: f32,
    fine: f32,
    // Which patches the wind scoured or glazed, about 0.
    patches: f32,
    // Loose snow caught in streaks on the glaze.
    dust: f32,
}

// A place on the ground across and along the wind, m. It winds a little, or the
// sheets would repeat in straight rows.
fn windward(p: vec2f, wind: vec2f) -> vec2f {
    let q = vec2f(p.x * wind.y - p.y * wind.x, dot(p, wind));
    return q + vec2f(2.7 * sin(q.y * .061 + 1.3 * sin(q.x * .023)), 2.1 * sin(q.x * .083 + 1.7 * sin(q.y * .019)));
}

// Each sheet has one job: drifts of tens of metres and of a few, what the wind
// carved a hand to a stride wide, hollows the sun left, and grains. The kinds of
// snow differ in how much they have of each. On steep ground the sheets hang on
// the face and not over it, so nothing stretches.
// `slide` is how many pixels the ground goes while the shutter is open.
fn untouched(w: vec3f, n: vec3f, a: vec4f, b: vec4f, thin: f32, dx: vec3f, dy: vec3f, slide: vec2f) -> Fresh {
    let blow = normalize(frame.look.yz + vec2f(.034, .094));
    let powder = a.x;
    let wind = a.z;
    let crust = b.x;
    let wet = b.y;
    let smoothed = 1. - .85 * a.y;
    let across = vec2f(blow.y, -blow.x);
    let q = windward(w.xz, blow);
    let qx = vec2f(dot(dx.xz, across), dot(dx.xz, blow));
    let qy = vec2f(dot(dy.xz, across), dot(dy.xz, blow));
    // The wind packs the slopes that face it and drops its load behind them.
    let scoured = saturate(.5 - 1.3 * dot(n.xz, blow));
    // Broad enough to do without following the length of the pixel.
    let wide = 2. * (textureSampleGrad(grains, bilinear, q / 167., DRIFT, qx / 167., qy / 167.) - 128. / 255.);
    let bare = saturate(scoured + .9 * wide.w);
    var out = Fresh(vec3f(0.), .45 * wide.z, 0., wide.w, 0.);
    let broad = (across * wide.x + blow * wide.y) * (.19 + .12 * wind) * smoothed;
    let seen = shown(thin, vec4f(1.5, .6, .3, .04));
    let amount = vec4f(
        (.19 * powder + .17 * wind + .11 * crust + .12 * wet) * (1.2 - .7 * bare),
        // The windward face catches low sun. Keep the powder exposure
        // threshold so sheltered snow needs no extra ridge sample.
        max(0., (.225 * powder + .60 * wind + .55 * crust) * (.16 + 1.05 * smoothstep(.12, .85, bare)) - .10),
        .28 * wet + .17 * crust,
        .13 + .05 * powder + .10 * crust + .13 * wet + .05 * wind - .08 * a.w,
    ) * vec4f(vec3f(smoothed), 1. - .65 * a.y) * seen;
    // Irregular banks on a steep powder face have relief between the
    // large drifts and individual grains. Soften them under a moving
    // camera, with the same shutter footprint as the wind ridges.
    let slopeLoad = .56 + .44 * (1. - smoothstep(.72, .99, n.y));
    let swept = length(qx * slide.x + qy * slide.y);
    let banks = powder * smoothed * seen.z * slopeLoad * (1. - smoothstep(.08, .33, swept));
    // Up to about 40 degrees the view from above alone will do: it stretches by a third.
    var face = pow(abs(n), vec3f(6.));
    face = max(face / (face.x + face.y + face.z) - .28, vec3f(0.));
    face /= face.x + face.y + face.z;
    var rise = vec3f(0.);
    // Most slopes need only the view from above (Y). Keep the X, Y, Z
    // order wherever a side contributes to the blend.
    let sides = i32(face.x + face.z > 0.);
    for (var i = 1 - sides; i <= 1 + sides; i++) {
        let k = face[i];
        if k <= 0. {continue;}
        var at = q;
        var ax = qx;
        var ay = qy;
        if i == 0 {at = w.zy; ax = dx.zy; ay = dy.zy;}
        if i == 2 {at = w.xy; ax = dx.xy; ay = dy.xy;}
        var sum = vec2f(0.);
        if seen.x > 0. {
            let s = sheet(DRIFT, 19., at, ax, ay);
            sum += s.xy * amount.x;
            out.high += k * s.z * .7 * seen.x;
            if banks > .01 {
                // The wind smooths over some hollows and leaves clusters
                // of smaller rolls on the exposed shoulders.
                let warp = 1.94*wide.zw + .23*s.zw
                    + .21 * sin(at.yx * vec2f(1.21, .84));
                let roll = sheet(DRIFT, 4.39, at + warp, ax, ay);
                let flake = sheet(GRAIN, 3.67, at - .81*warp, ax, ay);
                let openBank = .76*s.w + .38*wide.z + .32*roll.w - .27*wide.w;
                let relief = banks * (.24 + .90 * smoothstep(-.34, .51, openBank));
                sum += relief * (.73*roll.xy + .41*flake.xy);
                out.high += k * relief * (1.56*roll.z + .95*flake.z);
            }
        }
        // The long streaks in the wind sheet sit on the glaze. Keep
        // their spacing fixed where the amount of ice changes.
        let glaze = select(0., a.w, i == 1);
        if amount.y > 0. || glaze * seen.y > .01 {
            // Widen the pixel only along its travel. In that direction
            // add the shutter span in quadrature to sheet's usual width.
            // Fine ripples blur while the broader ridges stay in view.
            let path = slide / SHEET_SOFTEN;
            let motion = (ax * path.x + ay * path.y) / (1. + sqrt(1. + dot(path, path)));
            let s = sheet(CARVED, 10.3, at, ax + motion * path.x, ay + motion * path.y);
            out.dust += k * glaze * seen.y * smoothstep(.23, .62, s.w + .19 * wide.w);
            sum += s.xy * amount.y;
            // Wind strips the crust in islands, leaving darker snow
            // between them. Use the same filtered height as the ridges.
            let shell = crust * smoothed * seen.y;
            out.high += k * s.z * (amount.y + 1.60 * shell);
            out.patches += k * s.z * shell;
            out.patches += k * s.w * min(.5, 5. * amount.y);
        }
        if amount.z > .01 {
            let s = sheet(HOLLOW, 5.1, at, ax, ay);
            // Refrozen hollows catch light on their rims. Keep the low
            // spots dull and break up the glaze where the crust thaws.
            let thaw = smoothstep(-.32, .36, s.w + .55 * wide.w);
            let relief = amount.z * (.5 + 1.25 * thaw);
            sum += s.xy * relief;
            out.high += k * relief * (2.1 * s.z - .85 * thaw);
            out.patches += k * amount.z * (1.7 * s.z - thaw);
        }
        if seen.w > 0. {
            let s = sheet(GRAIN, 1.13, at, ax, ay);
            sum += s.xy * amount.w;
            out.fine += k * s.z * seen.w;
            // Millimetre-scale clusters between the larger sculpted
            // hollows. Filter by travel and by the grazing footprint.
            let near = (1.-smoothstep(.002,.010,thin)) * (1.-smoothstep(.004,.029,swept));
            if near>.01 && frame.effects.w<.5 {
                let granules=sheet(GRAIN,.287,at.yx,ax.yx,ay.yx);
                sum += granules.yx * near * amount.w * .71;
                out.fine += k * near * (.62*granules.z + .22*granules.w);
            }
        }
        if i == 0 {rise += k * vec3f(0., sum.y, sum.x);}
        if i == 1 {rise += k * vec3f(across.x * sum.x + blow.x * sum.y, 0., across.y * sum.x + blow.y * sum.y);}
        if i == 2 {rise += k * vec3f(sum.xy, 0.);}
    }
    rise += vec3f(broad.x, 0., broad.y);
    out.tilt = rise - n * dot(n, rise);
    return out;
}

// Diffuse moonlight scattered across the shadow of the lip. Compute the
// same penumbra on both sides of the switch from the near map to pastWalls.
// Return a multiplier for direct light and the spill into shade.
fn rimLight(p: vec3f, milled: f32, open: f32) -> vec2f {
    let lip = frame.moonRim[0];
    if lip.w <= 0. || milled <= 0. {return vec2f(1., 0.);}
    let axis = frame.moonRim[1];
    let plane = frame.moonRim[2];
    let delta = lip.xyz - p;
    let across = dot(delta.xz, vec2f(axis.z, -axis.x));
    let inside = across * sign(plane.w);
    // Where the ray passes the lip. Let the real shadow take over again
    // where the ends slope away, on the deck and close to the casting edge.
    let along = dot(delta.xz, axis.xz) - across * axis.w;
    let inset = min(lip.w - abs(along), min(inside, abs(plane.w) - inside));
    let span = max(.01, .08 * inside);
    let clear = -dot(delta, plane.xyz);
    let broad = smoothstep(-span, span, clear);
    // A strong hard-shadow component reads as a second edge inside
    // the penumbra. Keep just a trace of the actual contact shadow.
    let share = .90 * frame.head.w * milled * smoothstep(0., 2., inset)
        * (1. - smoothstep(.2 * span, span, abs(clear))) * (1. - veiled());
    // On the open side, modulate the light that got past the skier
    // and other casters, so their shadows stay attached to the snow.
    let direct = smoothstep(.5, .75, broad);
    return vec2f(mix(1., broad * direct, share), share * broad * (1. - direct) * open);
}

// A distant triangle can span a whole rock band. Interpolate the four
// stored grades before classifying the slope so the diagonal stays hidden.
fn ringGrade(p: vec2f, level: i32) -> vec2f {
    let cell=(p-.025)/frame.levels[level].z;
    let i=vec2i(floor(cell));
    let t=fract(cell);
    let lo=mix(textureLoad(base,i&vec2i(127),level,0).yz,
               textureLoad(base,(i+vec2i(1,0))&vec2i(127),level,0).yz,t.x);
    let hi=mix(textureLoad(base,(i+vec2i(0,1))&vec2i(127),level,0).yz,
               textureLoad(base,(i+1)&vec2i(127),level,0).yz,t.x);
    return mix(lo,hi,t.y);
}

fn cliffUp(p: vec2f, up: f32) -> f32 {
    let d=abs(p-frame.clipCentre);
    let r=max(d.x,d.y);
    let wall=1.-smoothstep(.12,.26,abs(up-.44));
    let k=wall*smoothstep(95.,180.,r)*(1.-smoothstep(720.,1000.,r));
    if frame.effects.w>.5 || k<=0. {return up;}

    // Match the moving handover in terrainVertex. Rings 6 through 9 are always resident.
    let level=6+min(3,i32(ceil(log2(max(1.,r/(57.*frame.levels[6].z))))));
    var grade=ringGrade(p,level);
    let morph=smoothstep(43.,57.,r/frame.levels[level].z);
    if level<9 && morph>0. {grade=mix(grade,ringGrade(p,level+1),morph);}
    return mix(up,inverseSqrt(1.+dot(grade,grade)),k);
}

@fragment fn snow(t: Tile) -> @location(0) vec4f {return surfaceColor(t);}

// A broad stripe at takeoff, then two sides and a crossbar every twelve metres.
// Vary both the centre and the density of the spray in snow coordinates.
fn gateDye(p: vec2f) -> vec3f {
    let pixel = fwidth(p);
    if any(p < frame.dyeBounds.xy) || any(p > frame.dyeBounds.zw) {return vec3f(1.);}
    for (var row = 0u; row < 4u; row++) {
        let bounds = frame.dye[row].bounds;
        if any(p < bounds.xy) || any(p > bounds.zw) {continue;}
        for (var i = 0u; i < 3u; i++) {
            let lip = frame.dye[row].lips[i];
            let band = frame.dye[row].bands[i];
            let delta = p - lip.xy;
            let across = vec2f(lip.w, -lip.z);
            let x = abs(dot(delta, across));
            let z = dot(delta, lip.zw);
            if band.x > 0. && x < band.x + 1. && z > -band.w - 2. && z < band.z + 1. {
                let footprint = vec2f(dot(pixel, abs(across)), dot(pixel, abs(lip.zw)));
                return jumpInk(p, vec2f(x - band.x, z), band, footprint);
            }
        }
    }
    return vec3f(1.);
}

fn jumpInk(p: vec2f, local: vec2f, band: vec4f, pixel: vec2f) -> vec3f {
    let spray = field(p * 1.6) - .5;
    let z = local.y + .13 * spray.x;
    let dx = local.x + .13 * spray.y;
    let onRun = 1. - smoothstep(-.16, .16, dx);
    let lip = (1. - smoothstep(.22, .41 + .45 * pixel.y, abs(z + .24))) * onRun;
    let d = z - band.y;
    let inside = smoothstep(-.38, .06, d) * (1. - smoothstep(band.z - .2, band.z + .1, z));
    let ramp = smoothstep(-band.w, -band.w + 2., z) * (1. - smoothstep(-.35, 0., z));
    let along = (1. - smoothstep(.085, .255 + .4 * pixel.x, abs(dx + .25))) * max(inside, ramp);
    let line = abs(d - round(d / 12.) * 12.);
    let across = (1. - smoothstep(.05, .20 + .4 * pixel.y, line)) * inside * onRun;
    let strength = max(max(.98 * lip, .84 * along), across * select(.58, .9, d < 1.));
    return mix(vec3f(1.), vec3f(.13, .40, .92), saturate(strength * (.98 + .48 * spray.z)));
}

fn surfaceColor(t:Tile)->vec4f{
    return tintedSnow(t, gateDye(t.p.xz + frame.eye.xz));
}

// Only the nap changes. Preserve tracks and their actual snow depths.
fn combed(p: vec2f, footprint: f32) -> f32 {
    let offset = p - frame.comb[0].xy;
    if frame.comb[0].x == 0. || dot(offset,offset) > 400. { return 0.; }
    var nearest = 9.;
    var age = 6.;
    for (var i = 0u; i < 6u; i++) {
        let span = frame.comb[i];
        let delta = p - span.xy;
        let along = span.zw - span.xy;
        let u = saturate(dot(delta,along)/max(.001,dot(along,along)));
        let away = delta - along * u;
        let d2 = dot(away,away);
        if d2 < nearest {
            nearest = d2;
            age = f32(i) + u;
        }
    }
    let d = sqrt(nearest);
    let fresh = (1.-smoothstep(2.29,2.44,d)) * (1.-smoothstep(2.,6.,age));
    let grooves = cos(d*(6.2831853/frame.groom.z)) * (1.-smoothstep(.008,.033,footprint));
    return fresh * (.115+.13*grooves);
}

fn tintedSnow(t: Tile, finish: vec3f) -> vec4f {
    let w = t.p + frame.eye.xyz;
    let p = w.xz;
    let dist = length(t.p);
    let v = -t.p / dist;
    let sun = frame.sun.xyz;
    let footprint=length(fwidth(p));
    let pixelFoot=foot(p);
    // Tracks are kept on maps seen from above, which cannot show them on a steep
    // built wall.
    let built=t.b.w<-.5;
    let milled=saturate(-1.-t.b.w);
    let mapped=select(1.,smoothstep(.5,.8,t.normal.y),built);
    let drawn=line(p,pixelFoot)*mapped;
    // Project last frame's pixel travel onto the local rib phase. The
    // rib footprint is the sum of spatial and shutter-time footprints.
    let across = t.combing.x;
    let acrossDir = t.combing.yz;
    let lines = across * (6.2831853 / frame.groom.z);
    let clip = straight(t.p);
    let old = frame.previous * clip;
    let viewport = frame.viewport.xy;
    // The slope derivatives measure pixels in the bent view. Follow the
    // same point through that lens at both ends of the exposure.
    let here = bend(clip, frame.lens);
    let there = bend(old, frame.lens);
    let travel = (there.xy / max(.001, there.w) - here.xy / here.w) * viewport * vec2f(.5, -.5);
    // On a replay cut the matrix already covers one exposure. With a
    // closed shutter it is identity and the travel is zero.
    let exposure = select(1., frame.groom.w, frame.groom.w > 0.);
    let shutter = abs(dot(travel, vec2f(dpdx(lines), dpdy(lines)))) * min(exposure, .5);
    // Bound both distances. An omitted pass is at least 150 m from
    // the lens, so it cannot affect a visible patch of corduroy.
    let reach = 1. - smoothstep(40., 75., max(dist, abs(across) * frame.groom.y));
    let ribFilter = (1. - smoothstep(.65, 3.12, fwidth(lines) + shutter)) * reach;
    // Filter out the metre-scale material classification before it
    // turns into isolated flecks. The archive still records long tracks.
    var land=terrainMap4(t.p);
    let outside=outsideMap(p);
    if outside>0. && outside<150. && frame.baked.z>0. {
        // Ease into open sky on the same apron used by the distant mesh.
        land=mix(rimLand(w),land,smoothstep(0.,150.,outside));
    }
    let svf=skyPast(land);
    let open=sunPast(t.p,land);
    let rim=rimLight(t.p,milled,open);
    let far=smoothstep(70.,175.,dist);
    let dx=dpdx(t.p);
    let dy=dpdy(t.p);
    // A machine has cut the built walls. Wind and sun have hardly had time for them.
    let kept=vec4f(t.a.x,mix(t.a.y,1.,milled),t.a.zw);
    let fresh=untouched(w,normalize(t.normal),kept,t.b,pixelFoot.thin,dx,dy,travel*exposure);
    var landscape=vec3f(0.);
    var rangeNormal = vec3f(0.);
    if far>0. {
        let n=normalize(normalize(t.normal)-fresh.tilt);
        rangeNormal = n;
        // Trees and towers still throw their shadows here, as far as the wide map knows them.
        let known=1.-smoothstep(250.,320.,dist);
        var lit=open*pastWalls;
        if known>0. {lit=mix(lit,sunThrough(t.p,n,0.,open),known);}
        let bounce=frame.ambient.rgb*svf*(.10+1.05*skyOn(n));
        let key=frame.direct.rgb*(lit*rim.x+rim.y)*sunOn(dot(n,sun));
        let polished = t.a.w * (1. - .85 * fresh.dust);
        let snowTint=vec3f(.89,.972,1.)-polished*vec3f(.24,.16,.08);
        var snow=(bounce+key)*snowTint*(1.+.10*fresh.high);
        if dist<480. && lit>.01 {
            let midGloss=(polished*.75+t.b.x*.45)*(1.-.88*milled);
            let horizonGuard=smoothstep(-.03,.18,dot(n,sun))*(1.-smoothstep(150.,480.,dist));
            snow+=lit*horizonGuard*glare(saturate(dot(n,normalize(v+sun))),midGloss,.5+.5*fresh.patches);
        }
        if dist<155. {
            snow+=snowTint*warmLamps(t.p,n,t.a.w*.6+t.b.x*.35);
        }
        // A built wall is snow however steep it is.
        // The same rock as close by, or it slides into view as the skier comes up to it.
        let rock=select(max(t.b.w,steep(cliffUp(p,normalize(t.normal).y))*(1.-t.a.y)),0.,built);
        landscape=alpineFace(w,n,lit,snow,rock,0.,dx,dy);
        landscape*=stainTint(stain(p,pixelFoot,drawn),dist);
    }
    var baseColor = landscape;
    if far < 1. {
        // The cells show shape and colour as long as pixels are finer than they are.
        let hill=normalize(vec3f(-t.ground.y,1.,-t.ground.z));
        let blur=max(max(smoothstep(.05,.11,pixelFoot.thin),smoothstep(.5,.8,pixelFoot.length)),coarse(p));
        var worn=block(p);
        if pixelFoot.length>.3 {
            let n=samples(pixelFoot,.4);
            for(var i=0.;i<n;i+=1.) {worn=max(worn,abs(block(spread(p,pixelFoot,i,n))));}
        }
        // Every sample says for itself whether it is a trench. Asked of their mean,
        // a trench far off would come and go with how it falls on the pixels.
        var dug=Dug();
        var deep=0.;
        var bend=vec2f(0.);
        if !built && (worn.x!=0. || worn.y>0.) {
            if blur<1. {
                let taps=samples(pixelFoot,.1);
                for(var i=0.;i<taps;i+=1.) {
                    let d=tent(spread(p,pixelFoot,i,taps),false);
                    dug.height+=d.height/taps;
                    dug.loose+=d.loose/taps;
                    let t=trench(d)/taps;
                    deep+=t;
                    bend+=d.slope*t;
                }
            }
            if blur>0. {
                var d=Dug();
                var far_deep=0.;
                var far_bend=vec2f(0.);
                let taps=samples(pixelFoot,.4);
                for(var i=0.;i<taps;i+=1.) {
                    let e=tent(spread(p,pixelFoot,i,taps),true);
                    let t=trench(e)/taps;
                    d.height+=e.height/taps;
                    far_deep+=t;
                    far_bend+=e.slope*t;
                }
                dug=Dug(mix(dug.height,d.height,blur),dug.loose*(1.-blur),vec2f(0.));
                deep=mix(deep,far_deep,blur);
                bend=mix(bend,far_bend,blur);
            }
        }
        let packed=max(0.,dug.loose-dug.height);
        // Broad heaps resolve further uphill than individual crumbs.
        // Their shape and colour fade with the same snow as the track.
        let heap = t.a.x * smoothstep(.001,.011,worn.x) * smoothstep(.001,.014,dug.height)
            * (1.-smoothstep(.065,.16,pixelFoot.thin));
        let printed=weight(p)*mapped*(1.-heap);
        let blend=printed*(1.-deep);
        let bent=t.ground.yz+bend;
        let ground=normalize(vec3f(-bent.x,1.,-bent.y));
        // On the floor of a trench each ski still leaves its own ribbon.
        let floor=deep*smoothstep(.72,.95,dot(ground,hill));
        var shade=1.;
        var slope=vec2f(0.);
        var print=vec4f(0.,min(1.,drawn*1.2),0.,0.);
        var ribbon=min(1.,drawn*3.);
        if printed > 0. {
            // The vertex pass already moved the surface. Offset the fine
            // relief by its signed height along the sightline on this slope.
            // At untouched snow the offset must be zero at every camera angle.
            let fade = (1. - smoothstep(5., 13., dist)) * blend * (1. - frame.effects.w);
            var pTrack = p;
            if fade > .01 {
                let ray = v.xz * (hill.y / max(dot(v, hill), .32));
                pTrack += ray * (clamp(detail(p).x, -.006, .006) * fade);
            }
            let fine=detail_filtered(pTrack,footprint);
            print=mix(print,fine,printed);
            ribbon=mix(ribbon,smoothstep(.02,.09,fine.w),printed);
            print.w=min(print.w,.012);
            let bed=printed*floor;
            let ex=vec2f(max(frame.grooves.w,footprint*.22),0);
            let ez=ex.yx;
            slope=vec2f(detail_filtered(pTrack+ex,footprint).x-detail_filtered(pTrack-ex,footprint).x,detail_filtered(pTrack+ez,footprint).x-detail_filtered(pTrack-ez,footprint).x)*(blend+.30*bed)/(2.*ex.x);
            let wall=detail_filtered(pTrack+normalize(sun.xz)*.033,footprint).x-fine.x;
            shade=1.-(blend+.25*bed)*smoothstep(.003,.023,wall-.033*sun.y);
        }
        // Height change, polish, loose and packed snow.
        let cells=vec4f(dug.height,min(1.,packed*80.)*(1.-.5*deep),dug.loose,packed)*deep;
        var cut=print*(1.-deep)+cells;
        cut.y=max(cut.y,floor*ribbon);
        let track=cut.y*(1.-blur);
        if deep>0. && blur<1. {
            let q=frame.lights[0]*vec4f(t.p,1.);
            let past=smoothstep(.75,.95,max(abs(q.x),abs(q.y)))*(1.-veiled());
            if past>0. {
                shade*=mix(1.,wallShade(p,dug.height,t.ground.yz),past*deep*(1.-blur));
            }
        }
        let powder = t.a.x;
        let cord = t.a.y;
        let wind = t.a.z;
        var ice = t.a.w;
        if ice * printed > .01 {ice *= 1. - .6 * printed * frost(p,footprint);}
        let crust = t.b.x;
        let wet = t.b.y;
        let hoar = t.b.z;
        let broken=(1.-blend*.85)*smoothstep(.045,.14,packed+dug.loose*1.4)*(1.-blur);
        // Rock is where the skis meet it. The wall of a trench is snow, and so is a groomed one.
        let rock=select(max(t.b.w,(1.-cord)*steep(hill.y+.04*fresh.patches)),0.,built);
        let rubble=broken*(1.-smoothstep(4.,14.,dist));
        // The polished centre is smooth. Loose snow bunches up on the walls
        // and the outer shoulder in small clods that stay put as the eye moves.
        let edge = max(smoothstep(.08, .62, length(bend)) * deep, smoothstep(.003, .025, dug.loose));
        let shoulder = edge * (1. - smoothstep(.009, .04, footprint)) * (1. - ice);
        var crumb=vec3f(0.);
        var pile = vec3f(0.);
        let lip = shoulder * (1. - heap) * (1. - wet) * (1. - rock) * (1. - cord)
            * (1. - smoothstep(.008,.025,footprint));
        if rubble + shoulder > .001 {
            // Under the running surface the loose grains have been crushed.
            crumb = crumbs(w) * (rubble * (1. - .84 * floor) + .62 * shoulder);
        }
        if lip > .001 {
            pile = flakePile(w.xz, vec2f(10.4, -7.8));
            let detail = 1. - smoothstep(.002, .009, footprint);
            if detail > .001 {
                pile += .54 * detail * flakePile(w.xz, vec2f(17., 28.));
            }
            pile *= lip;
        }
        if heap > .001 {
            let fan = fanRelief(p);
            pile += vec3f(fan.xy,fan.z-.34)*heap*.64;
        }
        let fine = 1. - smoothstep(.005, .025, footprint);
        // Loose snow lies on the ribs where a body slid. A ski throws up less.
        let ribs = sin(lines) * cord * ribFilter * (1. - max(track, smoothstep(.002, .006, cut.z)));
        // Passes run along the groomer. They stay in world space and disappear
        // where a ski has broken the surface.
        let intact = (1.-rock)*(1.-track)*(1.-broken);
        let length_wise = p.x + p.y;
        let lanePhase = across * .22 + .023 * sin(length_wise * .09);
        let joinLine = 1.-smoothstep(.006,.037,abs(fract(lanePhase+.5)-.5));
        let bump = acrossDir * (.093 * ribs) * fine;
        // Thrown snow is grainier than what fell.
        let left = max(intact, .2) + .8 * smoothstep(.001,.01,cut.z);
        // Light entering loose grains leaves through several neighbours.
        // Keep each edge, but soften the tiny normal changes inside drifts.
        let soft = frame.shot.z * saturate(.14 + .86 * powder + .54 * hoar + .35 * wind)
            * (1. - wet) * (1. - rock) * (1. - ice) * (1. - cord) * (1. - milled);
        let n = normalize(ground + crumb*.30 + vec3f(pile.x, 0., pile.y)
            - vec3f(slope.x, 0., slope.y) + vec3f(bump.x, 0, bump.y) * (1. - track * .8) - fresh.tilt * left * (1. - .3 * soft));
        // Raking low-sun micro-horizon self-shadowing in corduroy troughs.
        let sunAcrossCord = dot(sun.xz, acrossDir);
        let cordShadow = 1. - cord * ribFilter * (1. - track) * .42
            * saturate((abs(sunAcrossCord) * .42 - sun.y) * 2.3)
            * smoothstep(.22, -.78, sin(lines + .68 * sign(sunAcrossCord)));
        shade *= cordShadow;
        // Fade only once. The track mask already contains (1. - blur).
        let cavity = saturate(cut.y * .96 + cut.w * 4.) * (1.-.58*broken) * (1.-blur);
        // Use the snow surface for shadow placement. The ribs and grains
        // still catch the light, but cannot move a shadow across the slope.
        let reached = sunThrough(t.p, ground, deep, open);
        let lit = reached * shade;
        let glow = (lit * rim.x + rim.y) * sunOn(dot(n, sun)) * (1. - mix(.88, .16, deep) * cavity);
        let sky = frame.ambient.rgb * svf * (skyOn(n) + .05*fresh.high) + vec3f(.072,.071,.063)*(1.-lit)*(.58+.42*n.y)*sunshine();
        let light = frame.direct.rgb * glow;
        // Scraping soft snow exposes cooler, higher-gloss firm/icy subsurface base inside heavily carved lanes.
        let scrapedSub = smoothstep(.018, .085, packed) * (1. - smoothstep(.005, .026, dug.loose)) * (1. - rock) * (1. - blur);
        let polished = ice * (1. - .85 * fresh.dust * intact);
        let tint = vec3f(.89, .972, 1.) - polished * vec3f(.24, .16, .08) - wet * vec3f(.19, .18, .14)
            - scrapedSub * vec3f(.12, .06, .01);
        let fresnel = pow(1. - saturate(dot(n, v)), 4.);
        // The walls of a trench hide the sky that its floor would mirror; back-slopes hide sun glare.
        let glaze = saturate(polished + (.62+.5*fresh.patches) * crust + .12 * cord + scrapedSub * .28);
        // Even hard snow has a loose, rough skin after a pipe cutter passes.
        let gloss = saturate(glaze + track * (.58 - .45 * deep)) * (1. - .88 * milled);
        let horizonGuard = smoothstep(-.04, .16, dot(ground, sun));
        let shine = glare(saturate(dot(n, normalize(v + sun))), gloss, .5+.5*fresh.patches+.18*fresh.fine) * horizonGuard;
        let crystal = saturate(.10 + .045 * cord + .16 * powder + .36 * hoar + .08 * crust + .04 * ice) * (1. - wet) * (1. - rock);
        let radius = clamp(.86 + .23 * t.ground.x + hoar * .26, .75, 1.6);
        let pixel = 2. * clip.w * length(frame.inverse[1].xyz) * frame.viewport.w;
        // Two-octave seam-free microfacet glint (33% cheaper than 3 octaves, zero 45-deg slope seam).
        var sparkle = 0.;
        if glow > .01 && frame.direct.w > 0. {
            sparkle = max(
                crystals(w, ground, v, sun, pixel, 8.5, crystal, radius),
                crystals(w, ground, v, sun, pixel, 2.2, crystal, radius)
            );
        }
        let absorb = vec3f(.31, .21, .125);
        // Adjacent grooming passes overlap. Leave a faint change of nap at
        // their joins, well below the contrast of the individual ribs.
        let grooming = cord * (reach * (.015*sin(6.2831853*lanePhase) - .02*joinLine) + combed(p,footprint));
        let toned = 1. + .035 * ribs + intact * (grooming + .145 * fresh.high + (.155 - .042 * soft) * fresh.fine)
            + shoulder * (.10 * crumb.y + .055 * fresh.fine) + .27 * pile.z;
        // Light that comes down through a wall turns blue. A floor the sun reaches is white.
        let hidden = cutSky(p, dug.height) * (1. - rock);
        let diffuse = sky * (1. - t.blockedSky) * (1. - hidden.x * (.24 + absorb));
        var color = tint * (diffuse + light) * toned * (1. - cavity * mix(vec3f(.34), absorb * (1. - .75 * glow), deep));
        let facing = dot(hill.xz, sun.xz);
        color *= 1. + (1.-rock)*lit*clamp(.24*facing,-.12,.10);
        // Cool skylight scattered back from the walls of a powder trench.
        color += vec3f(.10, .19, .28) * frame.ambient.rgb * svf * deep * (1. - .68 * lit) * (.38 + .62 * cavity) * (1. - rock);
        // Ice already contributes to gloss. Even a glazed slope scatters the
        // sky over many grains, so keep a broad sheen at grazing angles.
        let rough = mix(.44 - .21 * gloss, .86, milled);
        let envRef = envReflect(reflect(-v, n), rough) * svf;
        // A polished track sharpens the reflection. Giving it more sky
        // as well can wash out the line as its finer profile appears.
        let mirror = (.08 + .25 * glaze * (1. - .88 * milled)) * (1. - .83 * milled);
        color += mix(vec3f(.68, .85, .98) * daylight(), envRef, .78) * fresnel * mirror * (1. - hidden.y) + lit * shine;
        // Backlit snow-crest subsurface scattering through powder rims, sastrugi ridges and lip crests.
        let crest = saturate(cut.z * 14. + max(0., dug.height) * 5. + max(0., fresh.high) * (.25 * wind + .10 * powder) * intact);
        let sss = mix(vec3f(.44, .84, 1.0), vec3f(1.05, .93, .80), .35 + .65 * lit)
            * pow(saturate(dot(v, -sun)), 2.5)
            * ((.055 + .14 * powder) * lit + .22 * crest * (1. - blur) * (.22 + .78 * lit) * smoothstep(-.38, .35, dot(n, sun)));
        let ridge = max(edge, smoothstep(.001, .009, cut.z + length(slope) * .009));
        let trace = frame.shot.z * (1. - frame.effects.w) * (1. - blur)
            * (1. - smoothstep(7., 15., dist)) * (1. - smoothstep(.01, .04, footprint))
            * ridge * (1. - heap) * (1. - wet) * (1. - ice) * (1. - rock) * (1. - veiled());
        color += sss * (1. - rock) * sunshine() * (1. - trace);
        // Loose snow is a little paler than the ground, by the light that falls on both.
        color *= 1. + vec3f(.15, .18, .2) * smoothstep(0., .03, cut.z) * (1. - trace);
        if trace * open > .001 {
            let path = snowPath(p, t.ground.yz, deep, blend);
            // Thin shoulders pass the sun's colour. Packed snow stops red
            // sooner than blue. A thick wall gets only ambient sky light, and so
            // does snow in the shadow of a skier or a tree.
            let through = exp(-path * vec3f(26., 17., 10.) * (1.35 - .58 * soft));
            let forward = pow(saturate(dot(v, -sun)), 3.);
            let back = 1. - smoothstep(-.2, .6, dot(n, sun));
            let scatter = (.11 + .48 * back + .56 * forward) * (.5 + .5 * soft);
            color += frame.direct.rgb * through * trace * scatter * open * reached
                * smoothstep(-.14, .16, dot(hill, sun)) * (1. - .6 * cavity);
        }
        let localLight = warmLamps(t.p, n, gloss);
        color += tint * localLight * toned * (1.-.34*cavity);
        let folded = saturate(.52 - pile.z - 1.8*dot(pile.xy,sun.xz));
        let cool = dot(color,vec3f(.30,.50,.20))*vec3f(.42,.64,1.13);
        color = mix(color,cool,heap*folded*.84)*(1.+.10*crumb.y);
        color += vec3f(1., .96, .83) * sparkle * frame.direct.w * glow * (.13+.87*smoothstep(.59,.97,dot(v,reflect(-sun,n))));
        if blur>0. {color*=mix(vec3f(1.),stainTint(stain(p,pixelFoot,drawn),dist),blur);}
        // Bare rock, and the snow that holds on its ledges.
        if rock>.01 {
            let c=crag(w,ground,dx,dy);
            let facing=saturate(dot(c.n,sun));
            // Ledges see more of the sky than the smooth face does.
            // Keep the warm light reflected off the surrounding snow.
            let bounce=sky*(1.5+.70*(c.n.y-ground.y));
            let bare=stone(c)*(bounce+frame.direct.rgb*lit*(.10+1.02*facing)+localLight);
            color=mix(color,bare,bared(c,ground,rock,0.));
        }
        baseColor = mix(color, landscape, far);
    }
    // The local and distant materials meet before the haze starts to change.
    // Apply it once to the result. Only the distant face needs a range normal.
    // Paint and cutter marks colour the snow, leaving the intervening air clear.
    baseColor *= finish;
    let bankHeight = t.p.y - frame.shot.y;
    if dist < 45. && abs(bankHeight) < 1.2 && !built {
        let slope = clamp(length(normalize(t.normal).xz), .16, .94);
        let windSpeed = length(frame.look.yz) * gust(t.p.xz);
        let tongues = field(p * 2.36);
        let crystals = field(p * 15.7 + tongues.yz);
        let above = (bankHeight - washHeight(p, windSpeed)) / slope;
        let beach = .52 + .18 * smoothstep(0., 13., windSpeed)
             + .43 * (tongues.x - .50) + .14 * (crystals.x - .50);
        let margin = above - beach;
        let soaked = (1. - smoothstep(-.24, .12, margin))
            * (1. - smoothstep(27., 45., dist));
        let fresh = frame.look.x * smoothstep(.08, .46, above + .19 * (tongues.z - .5));
        // Water between the grains smooths out the small hollows.
        let glass = envReflect(reflect(-v, normalize(t.normal)), .10);
        let body = baseColor * vec3f(.46,.50,.56) + .082 * glass;
        let lip = smoothstep(.005, .14, above);
        let sheet = mix(baseColor * vec3f(.21,.25,.31) + glass * .11, body, lip);
        let frost = .11 * smoothstep(-.12,.035,margin) * crystals.y;
        baseColor = mix(baseColor, sheet, soaked * (1. - fresh) * (1. - frost));
    }
    var haze = baseColor;
    if dist < 510. {haze = air(t.p, baseColor);}
    if dist > 180. {
        let distant = rangeAir(t.p, baseColor, rangeNormal, land.xyz);
        haze = mix(haze, distant, smoothstep(180., 510., dist));
    }
    return vec4f(haze, 1);
}
