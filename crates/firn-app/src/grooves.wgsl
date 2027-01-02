struct Slice {
    @builtin(position) pos: vec4f,
    @location(0) local: vec2f,
    @location(1) axis: vec2f,
    @location(2) across: vec4f,
    @location(3) contact: vec4f,
    @location(4) window: vec2f,
    // 0 for a ski, 1 for a pole, 2 for a limb, 3 for a runnel.
    @location(5) @interpolate(flat) kind: f32,
    // Log-stiffness hardness of the snow, ~0.06 in cold powder to 1 on ice.
    @location(6) @interpolate(flat) hardness: f32,
    @location(7) @interpolate(flat) left: f32,
    // World point, signed crosswind and accumulated fresh cover.
    @location(8) weather: vec4f,
}

// How far a broad wipe fades out past its ends in the lines, m. A chattering ski
// leaves the snow for about that long, and its patch should not fall into bars.
const FADE = .6;

@vertex fn stamp(@builtin(vertex_index) i: u32, @location(0) path: vec4f, @location(1) across: vec4f,
@location(2) profile: vec4f, @location(3) relative: vec4f, @location(4) weather: vec4f) -> Slice {
    let uv = array<vec2f, 6>(vec2f(-1, -1), vec2f(1, -1), vec2f(-1, 1), vec2f(-1, 1), vec2f(1, -1), vec2f(1, 1))[i];
    // Along the way and across it, with room for the soft edges and the mask.
    let long = vec2f(-across.y, across.x);
    let texel = across.w / 3072.;
    let fade = select(.12, FADE, texel > .02 && profile.z > 0.);
    let room = select(vec2f(across.z + .33), vec2f(across.z + .22, max(fade, texel)), relative.z < 1.);
    let local = long * uv.y * (abs(dot(path.zw, long)) * .5 + room.y) + across.xy * uv.x * room.x;
    let clip = (path.xy + local / across.w) * vec2f(2, -2) + vec2f(-1, 1);
    return Slice(vec4f(clip, 0, 1), local, path.zw, across, profile, relative.xy + local, floor(relative.z),
        relative.w, 1. - 4. * fract(relative.z), vec4f(weather.xy + local, weather.zw));
}

// What a pole tip leaves: a narrow groove with round ends and a low lip.
fn furrow(p: vec2f, axis: vec2f, width: f32, depth: f32) -> vec4f {
    let size = dot(axis, axis);
    let u = select(0., dot(p, axis) / size, size > 1e-6);
    let r = length(p - axis * clamp(u, -.5, .5));
    let soft = smoothstep(.006, .03, depth);
    let bowl = 1. - smoothstep(width * .3, width + .016 + .022 * soft, r);
    // No lip across the ends, where the next slice goes on.
    let beside = 1. - smoothstep(.5, .5 + .012 / max(.012, sqrt(size)), abs(u));
    let lip = (1. - smoothstep(0., .022, abs(r - width - .022))) * beside;
    let mask = 1. - smoothstep(width + .04, width + .08, r);
    return vec4f(sqrt(depth / .38 * bowl), lip * min(.08, depth * 4.), bowl * mix(.45, .28, soft), mask);
}

fn scatter(cell: vec2u) -> f32 {
    var h = (cell.x * 1597334677u) ^ (cell.y * 3812015801u);
    h = (h ^ (h >> 15u)) * 2246822519u;
    return f32((h ^ (h >> 13u)) & 0xffffu) / 65535.;
}

// Lumps about `size` texels wide that stay where they are in the world, 0 to 1.
fn lumps(at: vec2f, size: f32) -> f32 {
    let p = at / size;
    let c = vec2u(vec2i(floor(p)));
    let f = fract(p);
    let w = f * f * (3. - 2. * f);
    let o = vec2u(1, 0);
    return mix(mix(scatter(c), scatter(c + o), w.x), mix(scatter(c + o.yx), scatter(c + o.xx), w.x), w.y);
}

// What a part of a fallen body leaves. On firm snow a shallow smear, combed
// along the slide, with crumbs on it and beside it. On ice only the scratches
// of zips and buckles and some dust. In soft snow the cells have the trough,
// and this only strews lumps in it and beside it.
fn smear(s: Slice) -> vec4f {
    let width = s.across.z;
    let depth = s.contact.x;
    let slid = s.contact.z;
    let soft = smoothstep(.026, .078, depth);
    let ice = smoothstep(.80, .95, s.hardness) * (1. - soft);
    // A bar with round corners: a limb is about as wide as those, and a ski
    // that slides sideways a lot wider.
    let corner = min(width, .1);
    let x = dot(s.local, s.across.xy);
    let y = abs(dot(s.local, vec2f(-s.across.y, s.across.x))) - length(s.axis) * .5;
    let r = length(max(vec2f(0.), vec2f(abs(x) - width + corner, y))) + width - corner;
    let coarse = lumps(s.pos.xy, 5.);
    let crumb = lumps(s.pos.xy + 1371., 2.2);
    let drift = smoothstep(.3, .75, lumps(s.pos.xy + 211., 22.));
    // The edge of the mark wanders, as cloth and limbs are not a tool.
    let ragged = r + (coarse - .5) * .045;
    let body = 1. - smoothstep(width * .45, width + .03, ragged);
    // Lanes keep their place on the limb, so a scratch goes on from mark to mark.
    let lane = lumps(vec2f(x / .0125 + 512., .5), 1.6);
    let comb = mix(coarse, lane, .8 * slid);
    let scratch = smoothstep(.62, .9, lane) * slid * (.35 + .65 * drift);
    let press = body * mix(.35 + .65 * comb, scratch, ice) * (1. - soft);
    let crumbs = smoothstep(.45, .85, crumb) * (.25 + .75 * drift);
    let beside = 1. - smoothstep(0., .05, abs(ragged - width - .02));
    // Clods get rarer and smaller away from the trough.
    let near = 1. - smoothstep(.03, .24, ragged - width);
    let big = smoothstep(.82 - .28 * near, 1.05 - .22 * near, lumps(s.pos.xy + 733., 7.));
    let small = smoothstep(.8 - .25 * near, 1. - .15 * near, coarse);
    let strewn = near * max(.4 * small, .75 * big) * (.4 + .6 * drift) * soft;
    let loose = max(max(beside * .4, body * .3) * crumbs * (1. - soft) * (1. - .85 * ice), strewn);
    // From .79 up the snow gets darker, and below that ice gets white. See
    // `detail` and `frost` in snow.wgsl.
    let dark = select(0., .79 + .18 * mix(.5, .42, ice) * press, press > .02);
    let dust = .66 * ice * max(body, .7 * beside) * smoothstep(.2, .7, mix(crumb, lane, .6 * slid)) * (.3 + .7 * drift);
    let mask = 1. - smoothstep(width + .14, width + .28, r);
    return vec4f(sqrt(mix(min(depth, .006), .001, ice) / .38 * press), loose, max(dark * mix(1., step(.25, press), ice), dust), mask);
}

// How much a ski runs on its whole base and on neither edge, 0 to 1, from the
// depth of both edges. Up to about ten degrees the centre of pressure
// moves across the base. Keep this in step with bands::FLAT.
fn flatness(edges: vec2f, width: f32) -> f32 {
    return 1. - smoothstep(0., .17, abs(edges.x - edges.y) / (2. * width));
}

// Height is measured from undisturbed snow. A tail skimming a trough
// can be below that surface while bearing almost no weight. Keep the
// trough in the cells, but let the little edge and its lip release.
fn edgeLoad(pressure: f32, soft: f32) -> f32 {
    return mix(.08 + .92 * smoothstep(60., 1450., pressure), 1., soft);
}

// Powder collects in the lee of the upwind lip. Sample the patch in
// metres, so a new band, map wrap or camera cut cannot move it. Hard
// edges and ice retain their original contrast and width.
fn remaining(s: Slice) -> f32 {
    if s.weather.w <= 0. { return s.left; }
    let across = dot(s.local, s.across.xy) / max(.035, s.across.z);
    let shelter = saturate(-s.weather.z * across * 1.45);
    let pocket = .18 + 1.25 * lumps(s.weather.xy * 10. + 31., 1. / .23);
    return s.left * exp(-s.weather.w * pocket * (.46 + 2.8 * shelter));
}

// Maximum blending unions overlapping slices. Separate positive and
// negative lobes keep a later cut from inheriting a bright raised rim.
@fragment fn imprint(s: Slice) -> @location(0) vec4f {
    let left = remaining(s);
    let d = freshPrint(s);
    // Depth is stored as a square root. The dark part of the polish
    // channel starts at .79, so fade its contrast above that threshold.
    let line = .79 + (d.z - .79) * left;
    // In powder the whole channel shows, not just the very top. Keep
    // a filling trench from turning into a dark polished scratch.
    let powder = smoothstep(.006, .020, d.x*d.x*.38);
    let polish = select(d.z*left, mix(line, d.z*left, powder), d.z>.79);
    return vec4f(d.x*sqrt(left), d.y*left, polish, d.w*sqrt(left));
}

fn freshPrint(s: Slice) -> vec4f {
    if any(abs(s.window) >= vec2f(s.across.w * .5)) {
        discard;
    }
    let width = s.across.z;
    if s.kind > 2.5 {
        // Flowing powder presses no polished edge. Match the rounded
        // footprint used to lift the loose skin from the contact cells.
        let r = length(s.local) / width;
        if r >= 1. {discard;}
        let w = saturate(1. - r*r);
        if s.contact.x < 0. {
            // The fan is raised in the cells. Draw the smaller crumbs
            // on top, only in proportion to the snow deposited here.
            let heap = min(1., -s.contact.x * 280.);
            let chips = lumps(s.pos.xy, 3.);
            let clods = smoothstep(.28, .78, lumps(s.pos.xy, 14.) + .32*(chips-.5));
            let lobes = lumps(s.pos.xy+71., 36.);
            let apron = heap*smoothstep(.04,.56,w+.42*(lobes-.5));
            let rough = apron*(.22+.78*clods)*(.38+.62*lobes);
            // Shallow hollows between the heaps pick up skylight.
            return vec4f(0., rough, .79+.055*apron*(1.-clods), sqrt(w));
        }
        // A scraped bed exposes dense snow in patches. The marks
        // overlap, so keep the gaps registered to the bed along with
        // the irregular crumbs shed on either side of the flow.
        let grain = lumps(s.pos.xy, 4.);
        let pocket = smoothstep(.26,.79,lumps(s.pos.xy,14.) + .44*(grain-.5));
        // The deepest footprints leave a small step at the fracture.
        // Break up its rim in the same coordinates as the exposed bed.
        let fracture = smoothstep(.034,.063,s.contact.x);
        let step = smoothstep(.31,.52,w+.14*(pocket-.5));
        let wash = mix(w*w,step,fracture)*(.48+.32*pocket);
        let side = abs(dot(s.local,s.across.xy))/width;
        let lip = smoothstep(.19,.68,side)*(1.-smoothstep(.60,1.,r));
        let crumbs = fracture*4.*step*(1.-step)*grain;
        let loose = lip*(.05+.35*grain)*pocket*smoothstep(.003,.022,s.contact.x);
        return vec4f(sqrt(min(.006,s.contact.x)/.38)*wash, max(loose,crumbs),
            .79+.079*wash, max(max(wash,crumbs),lip*pocket));
    }
    if s.kind > 1.5 {
        return smear(s);
    }
    if s.kind > .5 {
        return furrow(s.local, s.axis, width, s.contact.x);
    }
    let across = s.across.xy;
    let along = vec2f(-across.y, across.x);
    let u = clamp(dot(s.local, along) / max(.001, dot(s.axis, along)), -.5, .5);
    let q = s.local - s.axis * u;
    let x = dot(q, across);
    let y = dot(q, along);
    let deep = max(s.contact.x, s.contact.y);
    if deep <= 0. {
        discard;
    }
    let side = select(-1., 1., s.contact.x>s.contact.y);
    let tilt = mix(s.contact.y, s.contact.x, saturate(.5 + .5 * x / width));
    let mean_d = .5 * (s.contact.x + s.contact.y);
    let soft_pack = 1. - smoothstep(.18, .42, s.hardness);
    // Wide skis planing fast over powder sink only 2-4 cm; press a full-width
    // soft channel there instead of treating unbonded powder as hardpack.
    let soft = max(
        smoothstep(.026, .078, mean_d),
        soft_pack * smoothstep(.006, .026, max(mean_d, deep * .55)),
    );
    let ice = smoothstep(.80, .95, s.hardness) * (1. - soft);
    // Snow that was wiped and not cut: by the edge alone below 0, which leaves
    // the next print beside this one, and over the whole width above 0.
    let wiped = abs(s.contact.z);
    let skid = max(0., s.contact.z);
    let flat_raw = flatness(s.contact.xy, width);
    let flat_base = flat_raw * (1. - wiped) * (1. - soft);
    let whole = max(skid, flat_raw * wiped);
    // Rubble and scraped patches that stay where they are in the world, so that
    // print after print over the same snow brings out the same ones. Turned, or
    // the rows of the map would show as ribs.
    let turned = vec2f(.8 * s.pos.x + .6 * s.pos.y, .8 * s.pos.y - .6 * s.pos.x + 3072.);
    let grain = lumps(turned, 3.3);
    let scrap = lumps(turned + 503., 13.);
    let rough = smoothstep(.2, .8, .6 * grain + .4 * scrap);
    // Carry a lighter keel across the flat base. At neutral the sign can
    // change without a jump of a whole ski width in the cut or its shadow.
    let edge = width * side * (1. - max(skid, flat_raw));
    // Encode a broad squared-distance lobe in the polish channel. It
    // survives bilinear interpolation even for a sub-texel edge centre.
    let offset = max(0., abs(x - edge) - width * whole + wiped * .02 * (.5 * scrap + .5 * grain - .4));
    // Tip and tail of a ski that slides sideways come out of the snow slowly.
    let ends = skid * smoothstep(.1, .25, width);
    let uEdge = offset / (.041 + .022*wiped + .2*ends);
    let line = saturate(1. - uEdge * uEdge);
    let cut = 1. - smoothstep(.001, mix(.019, .012, ice), offset);
    let channel = 1. - smoothstep(width * .58, width + .055, abs(x));
    let track = mix(cut, channel, soft);
    let bed = flat_base * (1. - smoothstep(width * .32, width + .012, abs(x)));
    let blur = wiped * (1.-soft);
    let blend = 1. - smoothstep(.009, .028+.075*blur, abs(y));
    let scraped = mix(1., .25 + .5 * rough, blur);
    let depth = mix(min(deep, mix(.0045, .001, ice)) * scraped * (1. - flat_base), max(0., tilt), soft) * track
        + .0012 * bed * (1. - ice);
    let outside = side * x;
    let rimX = mix(width + .019, width + .062, soft);
    let rimWidth = mix(.024, .056, soft);
    let rimSide = 1. - smoothstep(.0, rimWidth, abs(outside - rimX));
    let rimBoth = soft * flat_raw * (1. - smoothstep(.0, rimWidth, abs(-outside - rimX)));
    let rim = max(rimSide, rimBoth);
    let polish = saturate(.52 + s.contact.w / 110000. + wiped * .15);
    // Polish fades more gradually than depth at the ends of a wipe.
    // Round the corners where the edge and tip falloffs meet.
    let tail=max(0.,abs(y)-.009);
    let endPolish=saturate(1.-tail*tail*5.6);
    // Polish shows from .79 up, see `detail` in snow.wgsl. A cut is dark, and a
    // wipe fainter and as uneven as the rubble in it. What hardly touched the
    // snow hardly shows, so that no print begins or ends as a rectangle.
    // A rolling ski may still carry weight at the boot while its tail
    // barely grazes the surface. Keep that grazing contact visible.
    let loaded = smoothstep(160., 2200., s.contact.w) * smoothstep(.0, .0006, deep);
    let buried = smoothstep(0., .0015, deep);
    let support = edgeLoad(s.contact.w, soft);
    let touch = mix(buried, max(buried, loaded), flat_base) * support;
    let strength = mix(1., mix(.876, .887, rough), wiped);
    // Reduce peak polish before applying the touch falloff. Doing this
    // after it can drive a shallow cut below the .79 visibility threshold.
    let whole_line = line * strength * mix(blend,endPolish,blur) * (1. - .118 * flat_base);
    let polished = select(whole_line, .79 + (whole_line - .79) * touch, whole_line > .79);
    let base_polish = (.79 * step(.001, bed) + (.074 + .008 * rough) * bed * touch) * blend;
    let faint = 1. - ice * mix(.125, .045, max(wiped, flat_base));
    let imprint=max(mix(polished,channel*blend,soft), base_polish) * faint;
    let lip = mix(.068 * polish * (1.-wiped) * (1. - flat_base) * (1. - .6 * ice), min(.13,deep),soft);
    // Crumbs that a wipe leaves lying on it.
    let crumbs = .16 * blur * (1. - ice) * touch * smoothstep(.62, .95, grain) * smoothstep(.0, .5, line);
    // Cover the entire derivative footprint of the mechanical cut.
    // A tighter mask lets one corner of a 5 cm cell poke through the wall.
    let mask = (1. - smoothstep(width + .122, width + .211, abs(x))) * blend;
    // Fade the depth at the tips of a broad wipe without breaking its polish.
    let pressure = mix(1., 1.-smoothstep(.54,1.,abs(x)/width), ends);
    return vec4f(sqrt(depth / .38 * pressure * support) * blend, max(rim * lip * support, crumbs) * blend, imprint, mask);
}

// The same track on a coarser map: how much darker a texel is on average. A
// line thinner than the texel gets fainter, never dotted.
@fragment fn line(s: Slice) -> @location(0) vec4f {
    if any(abs(s.window) >= vec2f(s.across.w * .5)) {
        discard;
    }
    let texel = s.across.w / 3072.;
    let width = s.across.z;
    let deep = max(s.contact.x, s.contact.y);
    if deep <= 0. {
        discard;
    }
    let size = max(.001, length(s.axis));
    let along = vec2f(-s.across.y, s.across.x);
    let x = dot(s.local, s.across.xy);
    let y = max(0., abs(dot(s.local, along)) - size * .5);
    let side = select(-1., 1., s.contact.x > s.contact.y);
    let mean_d = .5 * (s.contact.x + s.contact.y);
    let soft_pack = 1. - smoothstep(.18, .42, s.hardness);
    let soft = select(
        smoothstep(.026, .078, mean_d),
        max(smoothstep(.026, .078, mean_d), soft_pack * smoothstep(.006, .026, max(mean_d, deep * .55))),
        s.kind < .5,
    );
    let ice = smoothstep(.80, .95, s.hardness);
    let wiped = abs(s.contact.z);
    let skid = max(0., s.contact.z);
    let flat_raw = flatness(s.contact.xy, width);
    let flat_base = flat_raw * (1. - wiped) * (1. - soft);
    var middle = width * side * (1. - max(skid, flat_raw)) * (1. - soft);
    var half = mix(mix(mix(.016, width, flat_base), width + .015, skid), width + .01, soft);
    // As `detail` in snow.wgsl shades the full profile.
    var strength = .85 * mix(.76 * smoothstep(.79, .97, 1. - .12 * wiped), .39, soft);
    if s.kind < .5 {strength *= mix(smoothstep(0., .0015, deep), 1., soft) * edgeLoad(s.contact.w, soft);}
    strength *= mix(1., .3, flat_base);
    // As `faint` in `imprint` comes out.
    strength *= 1. - ice * (1. - soft) * mix(.55, .73, max(wiped, flat_base));
    if s.kind > .5 {
        middle = 0.;
        half = width;
        strength = .3;
    }
    if s.kind > 1.5 {
        // In soft snow the cells show the trough from far away as well.
        strength = mix(.24, .11, ice) * mix(.5, 1., skid) * (1. - soft);
    }
    if s.kind > 2.5 {
        // The long-range map sees the scraped skin in torn patches.
        // Never leave a pair of polished, parallel lines down the face.
        let bed = lumps(s.pos.xy, max(2., .28/texel));
        let edge = 1. - smoothstep(.23, 1., abs(x) / max(.01, width));
        strength = (.026 + .32*smoothstep(.33,.79,bed)) * edge * smoothstep(.002,.024,deep);
    }
    let cover = min(clamp((half + .5 * texel - abs(x - middle)) / texel, 0., 1.), 2. * half / texel);
    let end = 1. - smoothstep(.25, 1., y / texel);
    // A wide patch of a skid or a slide wears out towards its sides and in spots, as
    // the full profile does. Filled evenly it would look like a strip of paper. The
    // spots keep their place in the world, so they are the same on every map.
    let slid = select(skid * smoothstep(.1, .25, width), smoothstep(.04, .12, width), s.kind > 1.5);
    let broad = select(slid * (1. - soft), 0., s.kind > 2.5 || (s.kind > .5 && s.kind < 1.5));
    let spot = lumps(s.weather.xy, .34) * .65 + lumps(s.weather.xy + 77., .13) * .35;
    let spots = mix(spot, .5, smoothstep(.1, .4, texel));
    let side_fade = smoothstep(0., min(.45, width * .8), half - abs(x - middle) + (spots - .5) * .35 * width);
    let worn = mix(1., side_fade * (.75 + .5 * spots), broad);
    let past = mix(end, 1. - smoothstep(0., FADE, y), select(0., broad, s.kind < .5));
    return vec4f(strength * cover * past * worn * remaining(s), 0., 0., 0.);
}
