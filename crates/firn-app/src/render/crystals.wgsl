// A world-fixed jittered lattice, independent of the rings that move under it.
// Each 10 cm square sits in one 2x2 patch of the finest ring that covers it:
// the centres of all the rings are even texels.
struct IceBed {
    p: vec3f,
    up: vec3f,
    a: vec4f,
    b: vec4f,
}
var<workgroup> iceBed: array<IceBed, 9>;

struct IceGrain {
    centre: vec4f, // radius
    up: vec4f,     // integer shape and fractional tilt
    axis: vec4f,   // tint
}
struct IceDraw {
    vertices: u32,
    count: atomic<u32>,
    firstVertex: u32,
    firstInstance: u32,
    visible: array<IceGrain>,
}
@group(1) @binding(5) var<storage, read_write> iceDraw: IceDraw;

fn iceDice(seed: vec2i, salt: u32) -> vec4f {
    let cell = vec2u(seed);
    var h = (cell.x * 0x9e3779b9u + cell.y * 0x85ebca6bu + salt) + vec4u(0u, 127u, 353u, 991u);
    h = (h ^ (h >> vec4u(16))) * 0x7feb352du;
    h = (h ^ (h >> vec4u(15))) * 0x846ca68bu;
    return vec4f(h >> vec4u(8)) / 16777216.;
}

fn iceArea(a: vec2f, b: vec2f) -> f32 {
    return a.x * b.y - a.y * b.x;
}

// Use the very triangles the depth pass drew, including the groove under
// each ski. At a seam the middle vertex can slide to its neighbour, so
// neither a bilinear height nor the usual fixed diagonal will do.
fn iceSurface(xz: vec2f, guess: u32) -> IceBed {
    for (var i = 0u; i < 4u; i++) {
        let cell = (guess + i) % 4u;
        let corner = cell + cell / 2u;
        let a = iceBed[corner + 1u];
        let b = iceBed[corner + 3u];
        let edge = b.p.xz - a.p.xz;
        let delta = xz - a.p.xz;
        let area = iceArea(edge, delta);
        let c = iceBed[corner + select(0u, 4u, area < 0.)];
        let other = c.p.xz - a.p.xz;
        let det = iceArea(edge, other);
        if abs(det) < 1e-9 { continue; }
        let wb = iceArea(delta, other) / det;
        let wc = area / det;
        let wa = 1. - wb - wc;
        if min(wa, min(wb, wc)) >= -.00001 {
            let n = cross(b.p - a.p, c.p - a.p);
            return IceBed(a.p * wa + b.p * wb + c.p * wc, normalize(n * sign(n.y)),
                          a.a * wa + b.a * wb + c.a * wc,
                          a.b * wa + b.b * wb + c.b * wc);
        }
    }
    return IceBed();
}

const ICE_SIDE = 8u;

@compute @workgroup_size(ICE_SIDE, ICE_SIDE)
fn settleIce(@builtin(workgroup_id) group: vec3u, @builtin(num_workgroups) groups: vec3u,
             @builtin(local_invocation_id) id: vec3u, @builtin(local_invocation_index) i: u32) {
    let square = vec2i(floor((frame.eye.xz - .025) * 10.)) + vec2i(group.xy) - vec2i(groups.xy / 2u);
    var corner = square * 2;
    var ring = 0u;
    // The finest ring is centred at most 8.8 m from the lens (clip::middle).
    // The third ring reaches 12 m even with the camera looking away from the skier.
    for (; ring < 2u; ring++) {
        let local = corner - vec2i(frame.levels[ring].xy);
        if all(local >= vec2i(-60)) && all(local < vec2i(60)) { break; }
        corner = corner >> vec2u(1);
    }
    let origin = corner & vec2i(-2);
    let grid = frame.levels[ring];
    if i < 9u {
        let cell = origin - vec2i(grid.xy) + vec2i(60) + vec2i(vec2u(i % 3u, i / 3u));
        let t = terrainVertex(u32(cell.x + 128 * cell.y), ring);
        iceBed[i] = IceBed(t.p, t.normal, t.a, t.b);
    }
    workgroupBarrier();

    // First discard whole patches above/below the lens and outside the disc.
    if length(iceBed[4].p) > 2.6 { return; }
    let seed = square * i32(ICE_SIDE) + vec2i(id.xy);
    let dice = iceDice(seed, 0u);
    let within = (vec2f(id.xy) + .015 + .97 * dice.xy) / f32(ICE_SIDE);
    let xz = (vec2f(square) * .1 + .025 - frame.eye.xz) + within * .1;
    let guess = vec2u(clamp(floor((xz - iceBed[0].p.xz) / grid.z), vec2f(0.), vec2f(1.)));
    let bed = iceSurface(xz, guess.x + 2u * guess.y);
    let p = bed.p;
    let distance = length(p);
    if distance >= 1.88 || bed.b.w > .5 || bed.up.y < .48 { return; }
    let clip = onScreen(p);
    if clip.w < .05 || any(abs(clip.xy) > vec2f(clip.w + .04)) { return; }

    let coord = p.xz + frame.eye.xz;
    let grains = mass(coord);
    let scratch = detail(coord);
    let swept = max(smoothstep(.004, .022, grains.y - grains.x), weight(coord) * saturate(scratch.y + scratch.w * 130.));
    let tossed = smoothstep(.001, .012, max(grains.y, scratch.z));
    let hoar = bed.b.z;
    let dry = saturate(1. - bed.b.y - bed.a.w - 2. * bed.b.w);
    let loose = saturate(.51 + .32 * bed.a.x + .48 * hoar - .20 * bed.a.y - .24 * bed.b.x);
    let density = dry * mix(loose * (1. - swept), .90, tossed);
    if dice.z >= density { return; }

    // Shrink the least resolvable grains into the snow first. The largest
    // can still show at the boots from a helmet. No frame-varying dither.
    let pick = iceDice(seed, 3119u);
    let radius = (.00085 + .00245 * dice.w * dice.w) * (1. + .28 * hoar + .14 * tossed);
    let pixels = radius * frame.viewport.y / (clip.w * length(frame.inverse[1].xyz));
    let old = bend(frame.previous * straight(p), frame.lens);
    let travel = (clip.xy / clip.w - old.xy / max(.001, old.w)) * frame.viewport.xy * .5;
    let blur = length(travel) * frame.groom.w / max(1., pixels);
    let reach = (1. - smoothstep(.70, 1.88, distance)) * (1. - smoothstep(1., 5., blur));
    let size = radius * smoothstep(1.6, 4.5, pixels) * smoothstep(0., .18, density - dice.z)
        * smoothstep(.27 * pick.w, .65 + .27 * pick.w, reach);
    if size < .00004 { return; }

    // Orient with the actual snow face. Each crystal also has a permanent
    // turn and tilt of its own, so adjacent faces reflect different skies.
    let up = bed.up;
    let spin = 6.2831853 * pick.x;
    let axis = normalize(cross(up, vec3f(cos(spin), 0., sin(spin))));
    let kind = select(select(select(0., 1., pick.z > .17), 2., pick.z > .40), 3., pick.z > .63 || tossed > .5);
    let centre = p - up * (.058 * size);
    // Translucent facets can overlap. A still must blend them in lattice
    // order, independent of which workgroup reaches this point first.
    var slot: u32;
    if frame.shot.w > .5 {
        slot = (group.y * groups.x + group.x) * ICE_SIDE * ICE_SIDE + i;
    } else {
        slot = atomicAdd(&iceDraw.count, 1u);
    }
    iceDraw.visible[slot] = IceGrain(vec4f(centre, size), vec4f(up, kind + .5 * pick.y), vec4f(axis, pick.w));
}

struct IceFace {
    @builtin(position) pos: vec4f,
    @location(0) @interpolate(flat) p: vec3f,
    @location(1) @interpolate(flat) normal: vec3f,
    @location(2) @interpolate(flat) up: vec4f,
}

@vertex fn iceVertex(@location(0) centre: vec4f, @location(1) up: vec4f, @location(2) axis: vec4f,
                     @location(3) star: vec3f, @location(4) starN: vec3f,
                     @location(5) plate: vec3f, @location(6) plateN: vec3f,
                     @location(7) needle: vec3f, @location(8) needleN: vec3f,
                     @location(9) chip: vec3f, @location(10) chipN: vec3f) -> IceFace {
    if centre.w == 0. {
        return IceFace(vec4f(2.,2.,2.,1.), vec3f(0.), vec3f(0.), vec4f(0.));
    }
    let tilt = fract(up.w) * 1.90 - .475;
    let normal = normalize(up.xyz + cross(axis.xyz, up.xyz) * tilt);
    let basis = mat3x3f(axis.xyz, normal, cross(axis.xyz, normal));
    let kind = u32(up.w);
    let v = array(star, plate, needle, chip)[kind];
    let n = array(starN, plateN, needleN, chipN)[kind];
    let p = centre.xyz + basis * v * centre.w;
    return IceFace(onScreen(p), centre.xyz, basis * n, vec4f(up.xyz, axis.w));
}

@fragment fn iceLight(f: IceFace) -> @location(0) vec4f {
    let p = f.p;
    let v = normalize(-p);
    let n = select(-f.normal, f.normal, dot(f.normal, v) > 0.);
    let sun = frame.sun.xyz;
    let baseN = f.up.xyz;
    let land = terrainMap4(p);
    // The grain and the wall it sits in share one horizon. A crystal
    // in the shade of the opposite lip cannot reflect the sun.
    let at = p.xz + frame.eye.xz;
    let bed = mass(at);
    let under = hiddenSky(at, bed.x);
    let deep = smoothstep(.012,.070,bed.y - bed.x);
    let lip = detail(at + sun.xz * (.033 / max(.05, length(sun.xz)))).x - detail(at).x;
    let occlusion = 1. - weight(at) * (1. - deep) * smoothstep(.003,.023,lip - .033 * sun.y);
    let lit = sunThrough(p, baseN, deep, sunPast(p, land)) * occlusion;
    let light = mix(sunOn(dot(baseN, sun)), sunOn(dot(n, sun)), .24);
    let sky = frame.ambient.rgb * skyPast(land) * mix(skyOn(baseN), skyOn(n), .25)
        * (1. - under * vec3f(.55,.45,.365))
        + vec3f(.072,.071,.063)*(1.-lit)*(.58+.42*baseN.y)*sunshine();
    let tint = mix(vec3f(.79, .89, .98), vec3f(.95, .99, 1.), f.up.w);
    let body = tint * (sky + lit * frame.direct.rgb * light + warmLamps(p, n, .7));
    let reflection = reflect(-v, n);
    let rim = pow(1. - saturate(dot(v, n)), 4.);
    let reflected = envReflect(reflection, .18) * skyPast(land) * (.045 + .20 * rim) * (1.-under);
    let flash = pow(saturate(dot(sun, reflection)), 270.) * smoothstep(-.05, .24, dot(baseN, sun));
    let glint = lit * frame.direct.rgb * frame.direct.w * 3.2 * flash;
    // Most light travels through a millimetre of clear ice. The face
    // reflection is additive, even when looking into a shaded groove.
    let opacity = (.075 + .12 * f.up.w + .19 * rim) * (1. - .72 * under);
    let litFace = body * opacity + reflected * .41 + glint;
    return vec4f(litFace * dyed(at, .001), opacity);
}
