struct Options {
    bloom: vec4f,
    film: vec4f,
    output: vec4f,
    sun: vec4f,
    previous: mat4x4f,
    dof: vec4f,
    lens: vec4f,
    // Local contrast, sharpening, grain, snow on the glass.
    picture: vec4f,
    // Light meter: how much of a change it follows, the brightness it aims at,
    // the most it changes (all in stops), and the share it moves this frame.
    meter: vec4f,
    // Time, action lens, height the picture is stretched by, warmth of shade.
    more: vec4f,
    // White balance, and whether there are any shade and shafts.
    white: vec4f,
    // Photo Mode only: plane in metres, f-stop, peaking and disc rotation.
    photo: vec4f,
    // Corner transmission, red/blue offsets and slope of the focus plane.
    finish: vec4f,
}

@group(0) @binding(0) var<uniform> cfg: Options;
@group(0) @binding(1) var linear: sampler;
@group(0) @binding(2) var source: texture_2d<f32>;
@group(0) @binding(3) var glow: texture_2d<f32>;
@group(0) @binding(4) var effects: texture_2d<f32>;
@group(0) @binding(5) var depth: texture_depth_multisampled_2d;

// Compact the HDR gamut to a unit cube. Bake only when grading
// controls change, using half floats so dark blues survive interpolation.
@group(0) @binding(6) var film: texture_3d<f32>;
@group(0) @binding(7) var cube: texture_storage_3d<rgba16float, write>;
@group(0) @binding(8) var metered: texture_2d<f32>;
@group(0) @binding(9) var streaks: texture_2d<f32>;

const LUMA = vec3f(.23, .68, .09);

@compute @workgroup_size(4, 4, 4) fn develop(@builtin(global_invocation_id) id: vec3u) {
    let u = vec3f(id) / 31.;
    var c = u / max(1. - u, vec3f(.02));
    c = whiten(c);
    c = mix(vec3f(dot(c, LUMA)), c, cfg.film.y);
    c = pow(max(c, vec3f(0)), vec3f(clamp(cfg.film.z, .1, 3.)));
    // Let the brightest channel carry the other two through the shoulder.
    // Otherwise a sunlit snowbank turns grey well before the highlights
    // actually clip. The disc and specular glints can still go to white.
    let peak = max(c.r, max(c.g, c.b));
    let shoulder = (1. + .29 * peak) / (.94 + .71 * peak + .29 * peak * peak);
    let channel = c * (1. + .29 * c) / (.94 + .71 * c + .29 * c * c);
    let share = .68 * smoothstep(.42, 1.15, peak) * (1. - smoothstep(2.4, 4.8, peak));
    textureStore(cube, vec3i(id), vec4f(mix(channel, c * shoulder, share), 1));
}

// Snow in shade is lit by the sky alone and is far bluer than the eye sees it.
// A camera takes part of that out. Deep blue, as the sky itself, stays.
fn whiten(c: vec3f) -> vec3f {
    let l = dot(c, LUMA);
    let tint = c.b / max(c.r, 1e-4);
    let snow = smoothstep(1.15, 1.8, tint) * (1. - smoothstep(4., 7., tint)) * smoothstep(.02, .1, l);
    return mix(c, l * vec3f(.86, 1.01, 1.27), cfg.more.w * snow);
}

struct Quad {
    @builtin(position) p: vec4f,
    @location(0) uv: vec2f
}

fn corner(i: u32) -> Quad {
    let st = vec2f(f32(i&1u), f32(i>>1u)) * 2.;
    return Quad(vec4f(st * vec2f(2., -2.) + vec2f(-1, 1), 0., 1.), st);
}
@vertex fn screen(@builtin(vertex_index) i: u32) -> Quad {return corner(i);}

// One broken pixel (not a number, or without limit) must not spread. The sun's
// disc is about 14, so nothing real is cut off here.
const BRIGHTEST = 16.;
fn broken(c: vec3f) -> bool {
    return any((bitcast<vec3u>(c) & vec3u(0x7f800000u)) == vec3u(0x7f800000u));
}

// Half size. Colour is what glows; alpha is the brightness of the picture in
// stops, for the light meter and the local contrast.
@fragment fn bright(q: Quad) -> @location(0) vec4f {
    let at = vec2i(q.p.xy) * 2;
    let hi = vec2i(textureDimensions(source)) - 1;
    var sum = vec4f(0.);
    var good = 0.;
    for (var i = 0; i < 4; i++) {
        let c = textureLoad(source, min(at + vec2i(i & 1, i >> 1u), hi), 0).rgb;
        if broken(c) {continue;}
        let sane = clamp(c, vec3f(0.), vec3f(BRIGHTEST));
        // One very bright pixel alone counts for little. The sun is many.
        let trust = 1. / (1. + max(0., max(max(sane.x, sane.y), sane.z) - 4.));
        sum += vec4f(sane, log2(max(dot(sane, LUMA), .002))) * trust;
        good += trust;
    }
    sum /= max(good, .01);
    // A bright blue channel on a sunlit snowfield used to light up the
    // whole bloom chain. Keep the meter independent of this highlight pass.
    let m = mix(dot(sum.rgb, LUMA), max(max(sum.x, sum.y), sum.z), .18);
    return vec4f(sum.rgb * saturate((m - cfg.bloom.x) / max(.001, m)), sum.a);
}

// Jimenez 2014 13-tap downsample: suppresses box artifacts and firefly pulsing.
@fragment fn down(q: Quad) -> @location(0) vec4f {
    let t = (cfg.bloom.w * .9) / vec2f(textureDimensions(source));
    let a = textureSampleLevel(source, linear, q.uv + vec2f(-2., 2.) * t, 0);
    let b = textureSampleLevel(source, linear, q.uv + vec2f(0., 2.) * t, 0);
    let c = textureSampleLevel(source, linear, q.uv + vec2f(2., 2.) * t, 0);
    let d = textureSampleLevel(source, linear, q.uv + vec2f(-2., 0.) * t, 0);
    let e = textureSampleLevel(source, linear, q.uv, 0);
    let f = textureSampleLevel(source, linear, q.uv + vec2f(2., 0.) * t, 0);
    let g = textureSampleLevel(source, linear, q.uv + vec2f(-2., -2.) * t, 0);
    let h = textureSampleLevel(source, linear, q.uv + vec2f(0., -2.) * t, 0);
    let i = textureSampleLevel(source, linear, q.uv + vec2f(2., -2.) * t, 0);
    let j = textureSampleLevel(source, linear, q.uv + vec2f(-1., 1.) * t, 0);
    let k = textureSampleLevel(source, linear, q.uv + vec2f(1., 1.) * t, 0);
    let l = textureSampleLevel(source, linear, q.uv + vec2f(-1., -1.) * t, 0);
    let m = textureSampleLevel(source, linear, q.uv + vec2f(1., -1.) * t, 0);
    return e * .125 + (a + c + g + i) * .03125 + (b + d + f + h) * .0625 + (j + k + l + m) * .125;
}

// 9-tap tent filter upsample: smooth radial falloff with no diamond grid.
@fragment fn up(q: Quad) -> @location(0) vec4f {
    let t = (.85 * cfg.bloom.w) / vec2f(textureDimensions(source));
    let a = textureSampleLevel(source, linear, q.uv + vec2f(-t.x, t.y), 0);
    let b = textureSampleLevel(source, linear, q.uv + vec2f(0., t.y), 0);
    let c = textureSampleLevel(source, linear, q.uv + vec2f(t.x, t.y), 0);
    let d = textureSampleLevel(source, linear, q.uv + vec2f(-t.x, 0.), 0);
    let e = textureSampleLevel(source, linear, q.uv, 0);
    let f = textureSampleLevel(source, linear, q.uv + vec2f(t.x, 0.), 0);
    let g = textureSampleLevel(source, linear, q.uv + vec2f(-t.x, -t.y), 0);
    let h = textureSampleLevel(source, linear, q.uv + vec2f(0., -t.y), 0);
    let i = textureSampleLevel(source, linear, q.uv + vec2f(t.x, -t.y), 0);
    let s = (e * 4. + (b + d + f + h) * 2. + (a + c + g + i)) * (1. / 16.);
    return vec4f(s.rgb * .79, s.a);
}

// A faint star of light around what glows. It is soft, so a quarter of the size will do.
@fragment fn rays(q: Quad) -> @location(0) vec4f {
    var sum = vec3f(0.);
    // Pair adjacent taps using bilinear weights.
    for (var i = 0; i < 3; i++) {
        let t = array<f32,3>(1.3333333,3.4285714,5.)[i] / vec2f(textureDimensions(source));
        let dx = t * vec2f(1., .1);
        let dy = t * vec2f(-.1, 1.);
        sum += (textureSampleLevel(source, linear, q.uv + dx, 0).rgb + textureSampleLevel(source, linear, q.uv - dx, 0).rgb +
            textureSampleLevel(source, linear, q.uv + dy, 0).rgb + textureSampleLevel(source, linear, q.uv - dy, 0).rgb) * array<f32,3>(.30,.1166667,.04)[i];
    }
    return vec4f(sum * cfg.bloom.z, 1.);
}

// Depth-aware bilateral upsample of half-res AO, contact shadows and shafts.
// Prevents dark occlusion halos from bleeding across foreground skier/tree silhouettes.
fn sampleEffects(uv: vec2f, centerD: f32, fullSize: vec2f) -> vec2f {
    let effSize = vec2f(textureDimensions(effects));
    let effHi = vec2i(effSize) - 1;
    let fullHi = vec2i(fullSize) - 1;
    let h = uv * effSize - .5;
    let base = vec2i(floor(h));
    let f = fract(h);
    let bw = array<f32, 4>(
        (1. - f.x) * (1. - f.y),
        f.x * (1. - f.y),
        (1. - f.x) * f.y,
        f.x * f.y
    );
    var sum = vec2f(0.);
    var wSum = 0.;
    var bestVal = vec2f(1., 0.);
    var bestDiff = 1e9;
    for (var k = 0; k < 4; k++) {
        let off = vec2i(k & 1, k >> 1u);
        let tc = clamp(base + off, vec2i(0), effHi);
        let val = textureLoad(effects, tc, 0).xy;
        let sz = textureLoad(depth, clamp(tc * 2, vec2i(0), fullHi), 0);
        let sd = .06 / max(sz, 1e-5);
        let rel = abs(sd - centerD) / max(min(sd, centerD), .25);
        if rel < bestDiff {
            bestDiff = rel;
            bestVal = val;
        }
        let w = bw[k] * exp(-rel * 10.);
        sum += val * w;
        wSum += w;
    }
    return select(bestVal, sum / wSum, wSum > 1e-4);
}

// How bright the snow is: the bright parts of the picture count most, so that
// a dark valley does not wash out the slope in front of it. The middle counts
// more than the edges. Alpha is how far the kept value moves.
@fragment fn metering() -> @location(0) vec4f {
    var sum = vec2f(0.);
    for (var i = 0; i < 96; i++) {
        let at = (vec2f(f32(i % 12), f32(i / 12)) + .5) / vec2f(12., 8.);
        let off = (at - vec2f(.5, .62)) * vec2f(1., 1.3);
        let l = textureSampleLevel(source, linear, at, 0).a;
        let w = exp(-dot(off, off) * 5.) * exp2(2. * min(l, 1.5));
        sum += vec2f(l, 1.) * w;
    }
    return vec4f(sum.x / sum.y, 0., 0., cfg.meter.w);
}

// How much brighter to take the picture than set, in stops.
fn stops() -> f32 {
    let level = textureLoad(metered, vec2i(0), 0).x;
    return clamp((cfg.meter.y - level) * cfg.meter.x, -cfg.meter.z, cfg.meter.z);
}

// Which way the picture gets brighter around pixel `c`, with `l`, `r`, `u` and `d` next
// to it. The third number is how much of a clean edge this is: 1 where the light
// changes on one side only, 0 on a line one pixel wide.
fn slant(u: f32, l: f32, c: f32, r: f32, d: f32) -> vec3f {
    let by = vec2f(r - l, d - u);
    let most = max(max(abs(vec2f(r, d) - c), abs(c - vec2f(l, u))), vec2f(1e-5));
    let clean = saturate(abs(by) / most);
    return vec3f(by, dot(clean, clean));
}

// A pixel of the finished picture, and how bright it is.
fn weighed(at: vec2i, hi: vec2i) -> vec4f {
    let c = textureLoad(source, clamp(at, vec2i(0), hi), 0).rgb;
    return vec4f(c, c.g + .5 * (c.r + c.b));
}

// Adds a pixel at `off` from the place asked for, by a bell with a slight dip around it
// that is long along the edge and narrow across it.
fn along(sum: ptr<function, vec4f>, c: vec4f, off: vec2f, dir: vec2f, long: vec2f, dip: f32) {
    let v = vec2f(dot(off, dir), dot(off, vec2f(-dir.y, dir.x))) * long;
    let d2 = min(dot(v, v), 1. / dip);
    let bell = .4 * d2 - 1.;
    let window = dip * d2 - 1.;
    *sum += vec4f(c.rgb, 1.) * (1.5625 * bell * bell - .5625) * window * window;
}

// A smaller picture made larger, after EASU of AMD's FSR 1: from the twelve pixels
// around a place it finds the direction of an edge and blends along it, not across.
// Skis, poles and ridges keep a smooth outline where a plain filter shows steps.
// The result is drawn away from a soft blend of the same place. Both keep to the range
// of the four nearest pixels, so that nothing gets a halo.
@fragment fn enlarge(q: Quad) -> @location(0) vec4f {
    let soft = textureSampleLevel(source, linear, q.uv, 0);
    // Most snow and sky is alike all around, and ground that races past has no edges.
    let four = textureGather(1, source, linear, q.uv);
    let apart = max(max(four.x, four.y), max(four.z, four.w)) - min(min(four.x, four.y), min(four.z, four.w));
    if apart < .012 || soft.a >= .99 {return shown(soft.rgb * soft.rgb, q.p.xy);}
    let size = vec2f(textureDimensions(source));
    let place = q.uv * size - .5;
    let p = fract(place);
    let at = vec2i(floor(place));
    let hi = vec2i(size) - 1;
    let b = weighed(at + vec2i(0, -1), hi);
    let c = weighed(at + vec2i(1, -1), hi);
    let e = weighed(at + vec2i(-1, 0), hi);
    let f = weighed(at + vec2i(0, 0), hi);
    let g = weighed(at + vec2i(1, 0), hi);
    let h = weighed(at + vec2i(2, 0), hi);
    let i = weighed(at + vec2i(-1, 1), hi);
    let j = weighed(at + vec2i(0, 1), hi);
    let k = weighed(at + vec2i(1, 1), hi);
    let l = weighed(at + vec2i(2, 1), hi);
    let n = weighed(at + vec2i(0, 2), hi);
    let o = weighed(at + vec2i(1, 2), hi);
    let near = vec4f((1. - p.x) * (1. - p.y), p.x * (1. - p.y), (1. - p.x) * p.y, p.x * p.y);
    let edge = slant(b.w, e.w, f.w, g.w, j.w) * near.x + slant(c.w, f.w, g.w, h.w, k.w) * near.y +
        slant(f.w, i.w, j.w, k.w, n.w) * near.z + slant(g.w, j.w, k.w, l.w, o.w) * near.w;
    let slope = dot(edge.xy, edge.xy);
    let dir = select(edge.xy * inverseSqrt(max(slope, 1e-9)), vec2f(1., 0.), slope < 3e-5);
    let clean = edge.z * edge.z * .25;
    let stretch = 1. / max(abs(dir.x), abs(dir.y));
    let long = vec2f(1. + (stretch - 1.) * clean, 1. - .5 * clean);
    let dip = .5 - .29 * clean;
    var sum = vec4f(0.);
    along(&sum, b, vec2f(0., -1.) - p, dir, long, dip);
    along(&sum, c, vec2f(1., -1.) - p, dir, long, dip);
    along(&sum, e, vec2f(-1., 0.) - p, dir, long, dip);
    along(&sum, f, -p, dir, long, dip);
    along(&sum, g, vec2f(1., 0.) - p, dir, long, dip);
    along(&sum, h, vec2f(2., 0.) - p, dir, long, dip);
    along(&sum, i, vec2f(-1., 1.) - p, dir, long, dip);
    along(&sum, j, vec2f(0., 1.) - p, dir, long, dip);
    along(&sum, k, vec2f(1., 1.) - p, dir, long, dip);
    along(&sum, l, vec2f(2., 1.) - p, dir, long, dip);
    along(&sum, n, vec2f(0., 2.) - p, dir, long, dip);
    along(&sum, o, vec2f(1., 2.) - p, dir, long, dip);
    let sharp = sum.rgb / sum.w;
    let lo = min(min(f.rgb, g.rgb), min(j.rgb, k.rgb));
    let up = max(max(f.rgb, g.rgb), max(j.rgb, k.rgb));
    let amount = cfg.picture.y * (3.6 - 1.8 * soft.a);
    let crisp = clamp(sharp + (sharp - soft.rgb) * amount, lo, up);
    let mixed = mix(crisp, soft.rgb, saturate(3. * soft.a - 2.));
    return shown(mixed * mixed, q.p.xy);
}

// Draws a pixel away from its four neighbours, never past the brightest or
// darkest of them. No halo, and noise is not made worse at hard edges.
fn sharpen(c: vec3f, texel: vec2i, hi: vec2i, amount: f32) -> vec3f {
    let n = dot(textureLoad(source, clamp(texel + vec2i(0, -1), vec2i(0), hi), 0).rgb, LUMA);
    let s = dot(textureLoad(source, clamp(texel + vec2i(0, 1), vec2i(0), hi), 0).rgb, LUMA);
    let w = dot(textureLoad(source, clamp(texel + vec2i(-1, 0), vec2i(0), hi), 0).rgb, LUMA);
    let e = dot(textureLoad(source, clamp(texel + vec2i(1, 0), vec2i(0), hi), 0).rgb, LUMA);
    let l = max(dot(c, LUMA), 1e-4);
    let lo = min(l, min(min(n, s), min(w, e)));
    let up = max(l, max(max(n, s), max(w, e)));
    // Hard edges are crisp already. Pushing them brings back their steps.
    let soft = saturate(1.4 - 1.8 * (up - lo) / up);
    let to = clamp(l + (l - (n + s + w + e) * .25) * amount * soft, lo, up);
    return c * (to / l);
}

fn scatter2(p: vec2f) -> vec2f {
    var q = fract(vec3f(p.xyx) * vec3f(.1031, .1030, .0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.xx + q.yz) * q.zy);
}

// Flakes stuck to the glass, out of focus.
fn flakes(uv: vec2f, wide: f32, amount: f32) -> f32 {
    var cover = 0.;
    for (var k = 0; k < 2; k++) {
        let grid = select(vec2f(7., 7. / wide), vec2f(15., 15. / wide), k == 1);
        let cell = floor(uv * grid);
        for (var i = 0; i < 4; i++) {
            let c = cell + vec2f(f32(i & 1), f32(i >> 1u)) - step(fract(uv * grid), vec2f(.5));
            let r = scatter2(c + f32(k) * 71.);
            let more = scatter2(c + 19.7);
            let at = (c + .5 + (r - .5) * .7) / grid;
            // Only near the edges, away from the skier and the way ahead.
            let clear = smoothstep(.36, .66, length((at - vec2f(.5, .6)) * vec2f(1.2, 1.)));
            let there = smoothstep(0., .25, amount * clear - more.x);
            let d = length((uv - at) * grid) / (.06 + .14 * more.y);
            cover = max(cover, there * (1. - smoothstep(.2, 1., d)) * (.55 + .45 * more.y));
        }
    }
    return cover;
}

struct Whole {
    @builtin(position) p: vec4f,
    @location(0) uv: vec2f,
    // The same for all of the picture: what it is multiplied by, and where the sun
    // stands on it and how strong its ghost in the lens is.
    @location(1) @interpolate(flat) gain: vec3f,
    @location(2) @interpolate(flat) sun: vec3f,
}

@vertex fn whole(@builtin(vertex_index) i: u32) -> Whole {
    let q = corner(i);
    let sun = cfg.sun.xy / max(.001, cfg.sun.w) * vec2f(.5, -.5) + .5;
    var ghost = 0.;
    if cfg.sun.w > 0. && all(sun > vec2f(0)) && all(sun < vec2f(1)) {
        ghost = cfg.output.z * saturate(textureSampleLevel(glow, linear, sun, 0).r * .3);
    }
    return Whole(q.p, q.uv, cfg.film.x * exp2(stops()) * cfg.white.rgb, vec3f(sun, ghost));
}

// Inverse depth is affine in screen coordinates for a tilted plane.
fn photoDepth(uv: vec2f) -> f32 {
    return cfg.photo.x / max(.05, 1. + cfg.finish.w * (uv.y - .5));
}

// Reverse Z is .06 / forward metres. Defocus follows the difference in
// reciprocal distances. Ease off at landscape distances and measure the disc
// in fractions of picture height so the preview and full still agree.
fn photoBlur(q: Whole, size: vec2f, z: f32, color: vec3f) -> vec3f {
    let focus = photoDepth(q.uv);
    let scale = min(focus, 12.);
    let pixels = size.y / (60. * cfg.photo.y);
    let radius = min(1.2, abs(z / .06 - 1. / focus) * scale) * pixels;
    var sharp = color;
    if radius < 1. && cfg.picture.y > 0. && cfg.more.z == 1. {
        sharp = sharpen(color, vec2i(q.p.xy), vec2i(size) - 1, cfg.picture.y);
    }
    if radius < .4 {return sharp;}

    // A spiral with a stable rotation per pixel. Each exposure ray fills
    // different gaps in the disc. Reject taps whose blur cannot reach us,
    // keeping a sharp ski or pole out of the defocused background.
    let angle = scatter2(q.p.xy).x * 6.2831853 + cfg.photo.w;
    var dir = vec2f(cos(angle), sin(angle));
    var sum = color * .5;
    var weight = .5;
    for (var i = 0; i < 16; i++) {
        let r = sqrt((f32(i) + .5) / 16.) * radius;
        let uv = q.uv + dir * r / size;
        let pixel = clamp(vec2i(uv * size), vec2i(0), vec2i(size) - 1);
        let other = textureLoad(depth, pixel, 0);
        let otherFocus = photoDepth(uv);
        let reach = abs(other / .06 - 1. / otherFocus) * min(otherFocus, 12.) * pixels;
        let w = smoothstep(r - .35, r + .35, reach);
        sum += textureSampleLevel(source, linear, uv, 0).rgb * w;
        weight += w;
        dir = -.7373689 * dir + .6754903 * vec2f(-dir.y, dir.x);
    }
    return mix(sharp, sum / weight, smoothstep(.4, 1., radius));
}

// Trace the plane where it crosses geometry. A thin line shows on smooth
// snow, with nearby high-contrast detail picked out on the jacket and skis.
fn peakFocus(c: vec3f, z: f32, uv: vec2f) -> vec3f {
    let error = 1. - photoDepth(uv) * z / .06;
    let slope = fwidth(error);
    let width = clamp(1.3 * slope, .004, .026);
    let line = 1. - smoothstep(.15 * width, width, abs(error));
    let luma = dot(c, LUMA);
    let edge = smoothstep(.03, .14, fwidth(luma));
    let band = 1. - smoothstep(.018, .065, abs(error));
    let ink = mix(vec3f(.06, 1., .63), vec3f(0., .32, .23), smoothstep(.2, .7, luma));
    let strength = mix(.14, .68, smoothstep(.00025, .003, slope));
    return mix(c, ink, max(strength * line, .85 * band * edge));
}

fn replayRadius(distance: f32) -> f32 {
    return min(abs(distance - cfg.dof.x) / max(distance, .5) * cfg.dof.y, 6.);
}

// Everything that happens to the light between the mountain and the picture. Alpha is
// how much motion has blurred it: all of it from a way of five pixels on.
fn developed(q: Whole) -> vec4f {
    let size = vec2f(textureDimensions(source));
    let texel = vec2i(q.p.xy);
    let z = textureLoad(depth, texel, 0);
    let here = unbend(q.uv * vec2f(2, -2) + vec2f(-1, 1), cfg.lens);
    let reproject = bend(cfg.previous * vec4f(here, z, 1.), cfg.lens);
    let prev = reproject.xy / max(.001, reproject.w) * vec2f(.5, -.5) + .5;
    // How far the world goes on the picture while the shutter is open. The subject
    // travels with the camera, so depth reprojection is invalid on the rig. The middle,
    // where the skier looks, stays sharp.
    let center = textureLoad(source, texel, 0);
    let open = cfg.output.y * smoothstep(cfg.dof.z, cfg.dof.w, length(q.uv - .5));
    let way = (prev - q.uv) * size * open;
    // A longer way adds less and less, and never gets past the longest. So streaks still
    // grow at 40 m/s, and do not melt into an even white.
    let most = max(cfg.output.w * size.x, .001);
    let travel = way / sqrt(1. + dot(way, way) / (most * most));
    let span = length(travel);
    var streak = 0.;
    var c = center.rgb;
    let smear = smoothstep(.75, 1.5, span);
    let still = 1. - smear * max(center.a, 0.);
    let fast = smoothstep(3., 5., span) * step(.99, center.a);
    if cfg.photo.y > 0. {
        c = photoBlur(q, size, z, c);
    } else if cfg.dof.y > 0.001 && cfg.photo.x == 0. {
        let lin_d = 0.06 / max(z, 1e-5);
        var coc = replayRadius(lin_d);
        // The colour is already resolved. A thin ski can occupy three
        // samples while the first depth still belongs to the far slope.
        let subject = center.a >= 0. && center.a < .999;
        if subject && coc > .4 {
            for (var i = 1; i < 4; i++) {
                let d = .06 / max(textureLoad(depth, texel, i), 1e-5);
                coc = min(coc, replayRadius(d));
            }
        }
        if coc > 0.4 {
            // Replay blur is measured in display pixels. A six-pixel blur on
            // a half-size scene would otherwise cover twelve after enlargement.
            let radius = coc / max(cfg.more.z, 0.0001);
            var acc = c;
            var wsum = 1.0;
            for (var i = 0; i < 8; i++) {
                let a = f32(i) * 2.3999632;
                let r = sqrt((f32(i) + 0.5) / 8.0) * radius;
                let off = vec2f(cos(a), sin(a)) * r / size;
                let uv = clamp(q.uv + off, vec2f(0.0), vec2f(1.0));
                let tz = textureLoad(depth, clamp(vec2i(uv * size), vec2i(0), vec2i(size) - 1), 0);
                let td = 0.06 / max(tz, 1e-5);
                let tcoc = replayRadius(td);
                let tap = textureSampleLevel(source, linear, uv, 0);
                // A filtered tap can straddle the silhouette even when
                // its nearest depth is snow. Keep that colour out of the
                // background blur. Negative alpha belongs to spray.
                let crosses = center.a >= .999 && tap.a >= 0. && tap.a < .999;
                let weight = select(saturate(tcoc / max(coc, 0.5)), 1., td < lin_d);
                let w = select(weight, 0., crosses);
                acc += tap.rgb * w;
                wsum += w;
            }
            c = acc / wsum;
        } else if subject && cfg.picture.y > 0. && cfg.more.z == 1. {
            c = sharpen(c, texel, vec2i(size) - 1, cfg.picture.y);
        }
    } else if center.a > .99 && span > .75 && reproject.w > 0. {
        // Two looks for every five pixels of the way, or fewer of a long one. Each pixel
        // starts a little further along than the next, or a long way would show as a
        // row of copies.
        let looks = ceil(clamp(span * .4, 4., 8.));
        let first = fract(52.98292 * fract(dot(q.p.xy + 5.588 * floor(cfg.more.x * 480. % 64.), vec2f(.06711056, .00583715))));
        var sum = vec3f(0.);
        for (var k = 0.; k < looks; k += 1.) {
            let tap = textureSampleLevel(source, linear, q.uv + travel / size * ((k + first) / looks - .5), 0);
            sum += (tap.rgb - center.rgb) * step(.99, tap.a);
        }
        c += sum * smear / looks;
        streak = span / most;
    } else if cfg.picture.y > 0. && cfg.more.z == 1. {
        c = sharpen(c, texel, vec2i(size) - 1, cfg.picture.y * still);
    }
    if broken(c) {
        c = vec3f(exp2(textureSampleLevel(glow, linear, q.uv, 0).a));
    }
    if cfg.white.w > 0. {
        let ao = sampleEffects(q.uv, .06 / max(z, 1e-5), size);
        // Creases of what stands behind thrown snow do not show through it.
        let veil = saturate(-center.a / 7.);
        c = c * mix(ao.x, 1., veil) + ao.y * vec3f(1., .73, .43);
    }
    let around = textureSampleLevel(glow, linear, q.uv, 0);
    // Bumps and tracks are a few percent lighter or darker than the snow
    // around them. Raise that, and leave large steps such as a tree against
    // the snow as they are, so that nothing gets a halo.
    let off = log2(max(dot(c, LUMA), .002)) - around.a;
    // Grain drawn out along its way loses most of its contrast. Give some of it back, or
    // the snow that goes by fastest shows the least of it.
    c *= exp2((cfg.picture.x + 2. * streak) * off * exp(-off * off * 2.4));
    if q.sun.z > 0. {
        let ghost = (q.uv - .5 + (q.sun.xy - .5) * .46) * vec2f(size.x / size.y, 1.);
        let ring = abs(length(ghost) - .092);
        c += q.sun.z * (vec3f(.23, .63, 1.) * exp(-ring * 140.) + vec3f(1., .36, .09) * exp(-dot(ghost, ghost) * 260.));
    }
    c += cfg.bloom.y * around.rgb + textureSampleLevel(streaks, linear, q.uv, 0).rgb;
    if cfg.picture.w > .01 {
        let stuck = flakes(q.uv, size.x / size.y, cfg.picture.w);
        c = mix(c, max(exp2(around.a), .45) * vec3f(1.02, 1.08, 1.2) + .06, .5 * stuck);
    }
    let d = q.uv - .5;
    if cfg.finish.x > 0. {
        let radius2 = saturate(4. * dot(d * size, d * size) / dot(size, size));
        let shift = d * radius2;
        // The offsets describe the correction. Reverse them to simulate the glass.
        let red = textureSampleLevel(source, linear, q.uv - shift * cfg.finish.y, 0).r;
        let blue = textureSampleLevel(source, linear, q.uv - shift * cfg.finish.z, 0).b;
        c += clamp(vec3f(red - center.r, 0., blue - center.b), vec3f(-.14), vec3f(.14));
        c *= mix(1., cfg.finish.x, radius2 * radius2);
    }
    // A small wide-angle lens loses light and registration at the edge.
    // Keep the centre sharp, including on a small internal render target.
    let rim = cfg.more.y * smoothstep(.08, .50, dot(d,d));
    if rim > .001 {
        let off = d * (1.55 * rim) / size;
        let a = textureSampleLevel(source, linear, q.uv + off, 0).rgb;
        let b = textureSampleLevel(source, linear, q.uv - off, 0).rgb;
        let edge = vec3f(a.r, (a.g + b.g) * .5, b.b);
        c += clamp(edge - center.rgb, vec3f(-.42), vec3f(.42)) * (.50 * rim);
        c *= 1. - .24 * rim;
    }
    c = max(c * q.gain * (1. - cfg.film.w * dot(d, d)), vec3f(0.));
    c = textureSampleLevel(film, linear, (31. * c / (1. + c) + .5) / 32., 0).xyz;
    if cfg.photo.z > 0. { c = peakFocus(c, z, q.uv); }
    return vec4f(c, (2. * (1. - still) + fast) / 3.);
}

// A picture as large as the window.
@fragment fn grade(q: Whole) -> @location(0) vec4f {return shown(developed(q).rgb, q.p.xy);}

// A smaller one, for `enlarge`. The square root keeps ten bits fine enough in the dark,
// and edges are easier to find in it.
@fragment fn grade_small(q: Whole) -> @location(0) vec4f {
    let c = developed(q);
    return vec4f(sqrt(saturate(c.rgb)), c.a);
}

// The last step before the window, at `at` on it.
fn shown(c: vec3f, at: vec2f) -> vec4f {
    // Even without grain, half a step of noise hides the bands of a clear sky.
    let n = scatter2(at + fract(cfg.more.x) * 173.);
    let noisy = c * (1. + (n.x + n.y - 1.) * (.006 + cfg.picture.z + .012 * cfg.more.y));
    return vec4f(select(noisy, pow(noisy, vec3f(.45455)), cfg.output.x < .5), 1.);
}
