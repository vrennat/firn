@group(2) @binding(0) var trees: texture_2d_array<f32>;
@group(2) @binding(1) var treeSampler: sampler;
@group(2) @binding(2) var pbrAlbedo: texture_2d_array<f32>;
@group(2) @binding(3) var pbrDetail: texture_2d_array<f32>;
@group(2) @binding(4) var foliageAlbedo: texture_2d_array<f32>;
@group(2) @binding(5) var foliageDetail: texture_2d_array<f32>;
@group(2) @binding(6) var pbrSampler: sampler;
@group(2) @binding(7) var foliageSampler: sampler;

// One plant that the skier touches or touched, from `branches.rs`.
struct Bent {
    // The foot, at the height of the skier. w: 1, or 0 at the end of the list.
    at: vec4f,
    // From the trunk to the skier; angle of the branches there, rad; way round, 1 or -1.
    turn: vec4f,
    // Where a small plant bends and how far, rad.
    lean: vec4f,
}
@group(2) @binding(8) var<uniform> brushed: array<Bent, 32>;
// Up to the first size, m, a plant bends over as a whole. From the second on only
// its branches move.
const SMALL = vec2f(2.5, 4.5);
const IMP_CENTER_Y = .46;
const IMP_HALF_W = .34;
const IMP_HALF_H = .58;

const MAT_PLAIN = 0u;
const MAT_BARK = 1u;
const MAT_TIMBER = 2u;
const MAT_STONE = 3u;
const MAT_MASONRY = 4u;
const MAT_ICE = 5u;
const MAT_METAL = 6u;
const MAT_ROOF = 7u;
const MAT_SNOW = 8u;
const MAT_FOLIAGE = 9u;
const MAT_WINDOW = 10u;

struct Object {
    @invariant @builtin(position) pos: vec4f,
    @location(0) p: vec3f,
    @location(1) n: vec3f,
    @location(2) color: vec3f,
    @location(3) @interpolate(perspective, centroid) surface: vec4f,
    // For impostors (`bill.z >= 0`), channels already read by `mask` carry 3-view lookup
    // data so Metal dead-code-eliminates `p` and `n` from prepass and shadow passes:
    // `uv = (u, impLod)`, `pbrUv = (v0, v1)`, `props.y = v2`,
    // `fade = (low, high, w0, w1)` (flat), `bill = (cos, sin, shape, packed_l0_l1_l2)` (flat).
    // For non-impostors, `bill.w` carries flat per-tree `foliageLod`.
    @location(4) @interpolate(flat) fade: vec4f,
    @location(5) uv: vec2f,
    @location(6) @interpolate(flat) bill: vec4f,
    @location(7) pbrUv: vec2f,
    // x: baked vertex AO (0..1), y: extra (roughness override, foliage card layer, or imp v2),
    // z: prop material id, w: foot height for contact collars
    @location(8) props: vec4f,
}

// Cosine of elevation angle for an 8x8 octahedral grid vertex (matches `impostors::oct_dir`).
fn octCosElev(cell: vec2u) -> f32 {
    let a = (f32(cell.x) / 7.) * 2. - 1.;
    let b = (f32(cell.y) / 7.) * 2. - 1.;
    let px = .5 * (a + b);
    let pz = .5 * (a - b);
    let py = max(1. - abs(px) - abs(pz), 0.);
    let h2 = px * px + pz * pz;
    return sqrt(h2 / max(h2 + py * py, 1e-6));
}

// Rise per metre east and south, packed into one number. 0 is level.
fn slopeOf(packed: f32) -> vec2f {
    let east = floor(packed / 2048.);
    return select(vec2f(0.), (vec2f(east, packed - east * 2048.) - 1024.) / 256., packed > 0.);
}

@vertex fn prop(
    @location(0) pos: vec3f,
    @location(1) n: vec3f,
    @location(2) color: vec4f,
    @location(6) vertUv: vec2f,
    @location(7) vertMeta: vec4f,
    @location(3) origin: vec4f,
    @location(4) axis: vec4f,
    @location(5) atlas: vec4f,
) -> Object {
    let rot = mat2x2f(axis.xy, vec2f(-axis.y, axis.x));
    var localPos = pos;
    let windVec = frame.look.yz;
    let windSpeed = length(windVec);
    let blows = gust(origin.xz);
    // Pennant cloth flutter on bamboo lip/cliff markers (`0 < atlas.y < 0.6`).
    if atlas.y > 0. && atlas.y < .6 && pos.x > .05 {
        let rate = 7.5 + windSpeed * .65;
        let wave = sin(frame.eye.w * rate - pos.x * 8.2 + atlas.w)
            + .45 * sin(frame.eye.w * (rate * 1.63) - pos.x * 14.5 + atlas.w * 1.7);
        localPos.z += wave * pos.x * (.022 + .0045 * min(windSpeed * blows, 24.));
    }
    let isImpostor = atlas.x >= 0.;
    var p: vec3f;
    var normalOut: vec3f;
    var uv: vec2f;
    var outPbrUv = vertUv;
    var outProps = vec4f(0.);
    var impW01 = vec2f(0.);
    var impPacked = 0.;
    var bareAmount = max(atlas.z, 0.);

    if isImpostor {
        // 8x8 hemispherical octahedral impostor billboard. In orthographic shadow passes
        // (`frame.vp[3][3] > 0.5`), orient toward the sun so shadows keep full crown width;
        // in camera passes, blend the 3 nearest octahedral views with vertical-axis alignment.
        let center = origin.xyz + vec3f(0., IMP_CENTER_Y * origin.w, 0.);
        let isShadow = frame.vp[3][3] > .5;
        let viewDir = select(
            normalize(vec3f(-center.x, max(-center.y, 0.), -center.z)),
            normalize(vec3f(frame.sun.x, max(frame.sun.y, .05), frame.sun.z)),
            isShadow,
        );
        let upRef = select(vec3f(0., 1., 0.), vec3f(0., 0., 1.), viewDir.y > .995);
        let rightW = normalize(cross(upRef, viewDir));
        let upW = normalize(cross(viewDir, rightW));
        p = center + (rightW * (pos.x * IMP_HALF_W) + upW * (pos.y * IMP_HALF_H)) * origin.w;

        // Rotate view direction into tree-local coordinates (transpose of `rot`).
        let localDir = normalize(vec3f(
            axis.x * viewDir.x + axis.y * viewDir.z,
            max(viewDir.y, 0.),
            -axis.y * viewDir.x + axis.x * viewDir.z,
        ));

        let l1 = max(abs(localDir.x) + localDir.y + abs(localDir.z), 1e-5);
        let px = localDir.x / l1;
        let pz = localDir.z / l1;
        let g = vec2f(saturate(.5 * (px + pz) + .5), saturate(.5 * (px - pz) + .5)) * 7.;
        let base = min(vec2u(floor(g)), vec2u(6u));
        let f = g - vec2f(base);
        var c0: vec2u;
        var c1: vec2u;
        var c2: vec2u;
        var w: vec3f;
        if f.x + f.y <= 1. {
            c0 = base;
            c1 = base + vec2u(1u, 0u);
            c2 = base + vec2u(0u, 1u);
            w = vec3f(1. - f.x - f.y, f.x, f.y);
        } else {
            c0 = base + vec2u(1u, 1u);
            c1 = base + vec2u(1u, 0u);
            c2 = base + vec2u(0u, 1u);
            w = vec3f(f.x + f.y - 1., 1. - f.y, 1. - f.x);
        }
        // Sort views by descending weight (`w.x >= w.y >= w.z`) so shadows pick `c0`
        // directly and far impostors smoothly shed low-weight taps without popping.
        if w.y > w.x {
            let tc = c0; c0 = c1; c1 = tc;
            let tw = w.x; w.x = w.y; w.y = tw;
        }
        if w.z > w.y {
            let tc = c1; c1 = c2; c2 = tc;
            let tw = w.y; w.y = w.z; w.z = tw;
        }
        if w.y > w.x {
            let tc = c0; c0 = c1; c1 = tc;
            let tw = w.x; w.x = w.y; w.y = tw;
        }
        let dist = length(center);
        if isShadow {
            w = vec3f(1., 0., 0.);
        } else {
            // Continuous deadzone trims negligible 2nd/3rd views everywhere, and distance
            // shedding smoothly collapses far valley impostors from 3 -> 2 -> 1 view taps.
            w = max(w - vec3f(0., .10, .10), vec3f(0.));
            w.z *= 1. - smoothstep(130., 180., dist);
            w.y *= 1. - smoothstep(190., 260., dist);
            w /= max(w.x + w.y + w.z, 1e-5);
        }
        let shapeBase = u32(round(atlas.x)) * 64u;
        let l0 = shapeBase + c0.y * 8u + c0.x;
        let l1u = shapeBase + c1.y * 8u + c1.x;
        let l2u = shapeBase + c2.y * 8u + c2.x;
        // Pack three 8-bit layer indices (0..191) into exact 24-bit integer f32 (flat).
        impPacked = f32(l0 + l1u * 256u + l2u * 65536u);
        impW01 = w.xy;
        // Align vertical height across elevation rings by cos(elev_k) / cos(elev_cam) while
        // locking u = vertUv.x so the vertical trunk and spire tip never split across views.
        var v0 = vertUv.y;
        var v1 = vertUv.y;
        var v2 = vertUv.y;
        if !isShadow {
            let invCos = 1. / max(upW.y, .35);
            let vy = vertUv.y - .5;
            v0 = .5 + vy * clamp(octCosElev(c0) * invCos, .72, 1.38);
            v1 = .5 + vy * clamp(octCosElev(c1) * invCos, .72, 1.38);
            v2 = .5 + vy * clamp(octCosElev(c2) * invCos, .72, 1.38);
        }
        // Analytic isotropic mip level from billboard screen height (128 px atlas height).
        let fy = length(vec3f(frame.vp[0].y, frame.vp[1].y, frame.vp[2].y));
        let worldH = 2. * IMP_HALF_H * origin.w;
        let pxH = select(
            .5 * frame.viewport.y * fy * worldH / max(dist, 1.),
            768. * fy * worldH,
            isShadow,
        );
        let rawLod = clamp(log2(128. / max(pxH, 1.)), 0., 4.);
        let impLod = select(rawLod, round(rawLod), isShadow);
        uv = vec2f(vertUv.x, impLod);
        outPbrUv = vec2f(v0, v1);
        normalOut = vec3f(0., 1., 0.);
        outProps = vec4f(1., v2, 0., 0.);
    } else {
        var xz = rot * localPos.xz;
        let bend = .75 + .14 * min(windSpeed * blows, 24.);
        let phase = select(atlas.w, axis.x * 3.1 + axis.y * 5.4, atlas.y == 1.);
        let osc = sin(frame.eye.w * (1.52 + .06 * min(windSpeed, 15.)) + phase + pos.y)
            + .35 * sin(frame.eye.w * 3.1 + phase * 1.9 + pos.y * 2.1);
        let h2 = max(0., pos.y) * max(0., pos.y);
        var flex = vertMeta.y;
        var normal = n;
        if flex > 1. {
            let hinge = u32(flex);
            flex = f32(hinge & 31u) / 31.;
            // The full load already hangs low in the mesh.
            if atlas.z > 0. {
                let radial = normalize(vec2f(f32(hinge >> 18u), f32((hinge >> 12u) & 63u)) - 31.5);
                let root = f32((hinge >> 5u) & 127u) / 127.;
                let dir = rot * radial;
                if atlas.z >= 2. {
                    // Six nibbles per word, from the bottom up. A bare tip
                    // can overshoot its resting angle as it springs back.
                    let band = u32(root > .34) + u32(root > .61);
                    let part = band * 4u + u32(dir.x < 0.) + 2u*u32(dir.y < 0.);
                    let bits = select(bitcast<u32>(atlas.z), u32(atlas.w), part >= 6u);
                    bareAmount = .1 * f32((bits >> (4u*(part%6u))) & 15u);
                }
                // The snow cap filled the width between sprays of needles.
                // Leave the narrower woody rib when it falls, keeping the
                // length along the bough and the spread of the needles.
                if u32(vertMeta.z) != MAT_FOLIAGE {
                    xz -= (xz - dir*dot(xz,dir)) * (.76*saturate(bareAmount));
                }
                let angle = bareAmount*.15;
                let c = cos(angle);
                let s = sin(angle);
                let v = vec2f(dot(xz, dir), localPos.y - root);
                xz += dir * ((c-1.)*v.x - s*v.y);
                localPos.y = root + s*v.x + c*v.y;
                let side = dot(n.xz, radial);
                let flat = n.xz + radial*((c-1.)*side - s*n.y);
                normal = vec3f(flat.x,s*side+c*n.y,flat.y);
            }
        } else if atlas.z >= 2. && color.w == 1. {
            // The cap on the leader shares the top four sectors.
            let top = vec4u(u32(atlas.w)) >> vec4u(8,12,16,20);
            bareAmount = dot(min(vec4f(top & vec4u(15)), vec4f(10.)), vec4f(.025));
        }
        // A branch has the length it has. Wind and skiers turn it about the trunk, most of
        // that near the root, so that no part of it is pulled away from the rest.
        let lever = length(xz);
        var yaw = sin(frame.eye.w * (4.1 + .15 * min(windSpeed, 16.)) + phase * 2.3 + pos.x * 7. + pos.z * 5.)
            * .0052 * bend * flex * max(atlas.y, 0.) / max(lever, .12);
        var over = vec3f(0.);
        let small = 1. - smoothstep(SMALL.x, SMALL.y, origin.w);
        // Poles are as high as a skier, and plants on a slope lie along it: see `springy` in objects.rs.
        let springs = atlas.x < -1.;
        let whippy = select(1., -1. - atlas.x, springs);
        if (atlas.y > 0. || springs) && (flex > .001 || small > 0.) {
            for (var i = 0u; i < 32u; i++) {
                let b = brushed[i];
                if b.at.w <= 0. { break; }
                if distance(origin.xz, b.at.xz) > .85 { continue; }
                // Branches at the skier and ahead go along, those behind are free again.
                let around = b.turn.w * atan2(b.turn.x * xz.y - b.turn.y * xz.x, dot(b.turn.xy, xz) + 1e-6);
                let here = smoothstep(-.7, -.05, around) * (1. - smoothstep(.15, 1.5, around));
                let level = 1. - smoothstep(.8, 1.8, abs(origin.y + localPos.y * origin.w - b.at.y));
                yaw += b.turn.z * here * level * smoothstep(0., .35, flex) * (1. - small);
                over = vec3f(b.lean.xy, b.lean.z * small);
            }
        }
        let turned = mat2x2f(cos(yaw), sin(yaw), -sin(yaw), cos(yaw));
        xz = turned * xz;
        let flat = turned * (rot * normal.xz);
        normalOut = vec3f(flat.x, normal.y, flat.y);
        let sway = osc * .0045 * bend * h2 * atlas.y;
        let windLean = windVec * (blows * blows * .0013 * h2 * max(atlas.y, 0.));
        var stands = vec3f(xz.x + sway + windLean.x, localPos.y, xz.y + .32 * sway + windLean.y);
        // A small plant goes over like a fishing rod: along an arc as long as it is high.
        let arc = over.z * whippy * max(localPos.y, 0.);
        if abs(arc) > 1e-4 {
            let side = dot(over.xy, stands.xz);
            let to = stands.y * (1. - cos(arc)) / arc + side * cos(arc);
            stands = vec3f(stands.x + over.x * (to - side), stands.y * sin(arc) / arc - side * sin(arc), stands.z + over.y * (to - side));
            let into = dot(over.xy, normalOut.xz);
            let tipped = into * cos(arc) + normalOut.y * sin(arc) - into;
            normalOut = vec3f(normalOut.x + over.x * tipped, normalOut.y * cos(arc) - into * sin(arc), normalOut.z + over.y * tipped);
        }
        p = origin.xyz + stands * origin.w;
        // What stands on a slope goes on below its foot as far as the snow falls away.
        if atlas.z < 0. && pos.y < 0. { p.y += atlas.z; }
        // What lies there follows it. Only it has a slope and does not sway.
        if atlas.y == 0. { p.y += dot(p.xz - origin.xz, slopeOf(atlas.w)); }
        // A cable is never thinner than a pixel.
        if atlas.y < 0. { p = origin.xyz + pos + n * max(0., length(origin.xyz + pos) * .00045 - .03); }
        uv = vec2f(localPos.y * origin.w, origin.w);
        outProps = vec4f(vertMeta.x, vertMeta.w, vertMeta.z, localPos.y * origin.w);
        // Per-tree analytic isotropic foliage mip level, passed flat in `bill.w` so
        // `@fragment fn mask` never touches `t.p` or per-pixel derivatives.
        if u32(vertMeta.z + .5) == MAT_FOLIAGE && frame.vp[3][3] <= .5 {
            let fy = length(vec3f(frame.vp[0].y, frame.vp[1].y, frame.vp[2].y));
            let cardPx = .12 * max(origin.w, 1.) * (.5 * frame.viewport.y * fy) / max(length(origin.xyz), 1.);
            impPacked = clamp(log2(256. / max(cardPx, 1.)), 0., 5.);
        }
    }
    let bare = saturate(bareAmount) * step(.85, color.w);
    let tint = mix(color.rgb, vec3f(.012, .074, .056), bare);
    // From 2 up it is not snow that lies on it but how much it shines.
    let metal = color.w >= 2.;
    let snow = select(max(color.w, 0.) * (1. - bare), 0., metal);
    let shine = select(.065, color.w - 2., metal);
    return Object(
        onScreen(p),
        p,
        normalOut,
        tint,
        vec4f(shine, saturate(bareAmount), snow, max(-color.w, 0.)),
        vec4f(axis.zw, impW01),
        uv,
        vec4f(axis.xy, atlas.x, impPacked),
        outPbrUv,
        outProps,
    );
}

fn impostorAlpha(t: Object) -> f32 {
    let w0 = t.fade.z;
    let w1 = t.fade.w;
    let w2 = max(1. - w0 - w1, 0.);
    let lp = u32(t.bill.w);
    let ua = clamp(t.uv.x, .01, .99) * .5;
    let lod = t.uv.y;
    var a = 0.;
    if w0 > .01 {
        a += w0 * textureSampleLevel(trees, treeSampler, vec2f(ua, clamp(t.pbrUv.x, 0., 1.)), i32(lp & 255u), lod).w;
    }
    if w1 > .01 {
        a += w1 * textureSampleLevel(trees, treeSampler, vec2f(ua, clamp(t.pbrUv.y, 0., 1.)), i32((lp >> 8u) & 255u), lod).w;
    }
    if w2 > .01 {
        a += w2 * textureSampleLevel(trees, treeSampler, vec2f(ua, clamp(t.props.y, 0., 1.)), i32(lp >> 16u), lod).w;
    }
    return a;
}

// Adjacent LODs own disjoint subsets of the four MSAA samples, uniformly dithered with
// blue-noise IGN across the full [0, 1] transition band for smooth crossfades.
fn coverage(t: Object) -> u32 {
    if t.fade.x <= .001 && t.fade.y >= .999 {
        return 15u;
    }
    let prefix = array<u32, 5>(0u, 4u, 5u, 13u, 15u);
    let d = ign(floor(t.pos.xy));
    let lo = min(u32(floor(t.fade.x * 4. + d)), 4u);
    let hi = min(u32(floor(t.fade.y * 4. + d)), 4u);
    return prefix[hi] ^ prefix[lo];
}

fn foliageSample(uv: vec2f, layer: i32, lod: f32) -> vec4f {
    return textureSampleLevel(foliageAlbedo, treeSampler, clamp(uv, vec2f(0.), vec2f(1.)), layer, lod);
}

@fragment fn mask(t: Object) -> @builtin(sample_mask) u32 {
    if frame.vp[3][3] > .5 {
        if t.bill.z >= 0. {
            let ua = clamp(t.uv.x, .01, .99) * .5;
            let l0 = i32(u32(t.bill.w) & 255u);
            if textureSampleLevel(trees, treeSampler, vec2f(ua, clamp(t.pbrUv.x, 0., 1.)), l0, t.uv.y).w < .38 {
                discard;
            }
        } else if u32(t.props.z + .5) == MAT_FOLIAGE {
            let layer = i32(clamp(round(t.props.y), 0., 3.));
            if foliageSample(t.pbrUv, layer, 0.).w < .38 {
                discard;
            }
        }
    } else if t.bill.z >= 0. {
        if impostorAlpha(t) < .38 {
            discard;
        }
    } else if u32(t.props.z + .5) == MAT_FOLIAGE {
        let layer = i32(clamp(round(t.props.y), 0., 3.));
        if foliageSample(t.pbrUv, layer, t.bill.w).w < .38 {
            discard;
        }
    }
    return coverage(t);
}

// GGX microfacet specular (NDF * Vis * Fresnel).
fn ggxSpec(ndv: f32, ndl: f32, ndh: f32, vdh: f32, rough: f32, f0: vec3f) -> vec3f {
    let a = max(rough * rough, .003);
    let a2 = a * a;
    let dDen = ndh * ndh * (a2 - 1.) + 1.;
    let D = a2 / (3.14159265 * dDen * dDen);
    let k = (rough + 1.) * (rough + 1.) * .125;
    let gv = ndv / (ndv * (1. - k) + k);
    let gl = ndl / (ndl * (1. - k) + k);
    let F = f0 + (1. - f0) * pow(1. - vdh, 5.);
    return F * (D * gv * gl / max(4. * ndv * ndl, .001));
}

// 3D parallax interior room mapping behind lit/unlit alpine windows.
fn interiorRoom(uv: vec2f, viewDir: vec3f, n: vec3f, litStrength: f32) -> vec3f {
    let upRef = select(vec3f(0., 1., 0.), vec3f(1., 0., 0.), abs(n.y) > .95);
    let right = normalize(cross(upRef, n));
    let up = cross(n, right);
    // Ray direction into the room in local pane space (x right, y up, z into room).
    let d = vec3f(dot(-viewDir, right), dot(-viewDir, up), max(dot(-viewDir, -n), .08));
    let o = vec3f(uv * 2. - 1., 0.);
    // Intersect unit room box x in [-1,1], y in [-1,1], z in [0, 1.4].
    let tx = (select(-1., 1., d.x >= 0.) - o.x) / select(min(d.x, -1e-4), max(d.x, 1e-4), d.x >= 0.);
    let ty = (select(-1., 1., d.y >= 0.) - o.y) / select(min(d.y, -1e-4), max(d.y, 1e-4), d.y >= 0.);
    let tz = 1.4 / max(d.z, 1e-4);
    let tHit = min(min(tx, ty), tz);
    let hit = o + d * tHit;
    let isBack = tHit == tz;
    let isFloor = tHit == ty && d.y < 0.;
    let isCeil = tHit == ty && d.y >= 0.;
    let plank = .82 + .18 * sin(hit.y * 14. + hit.x * 3.);
    // Warm timber cabin walls, slightly darker ceiling & warm hearth glow on back wall.
    var wall = vec3f(.34, .18, .08) * plank;
    if isFloor { wall = vec3f(.20, .11, .05); }
    if isCeil { wall = vec3f(.26, .15, .07); }
    if isBack {
        let hearth = exp(-dot(hit.xy - vec2f(0., -.18), hit.xy - vec2f(0., -.18)) * 2.6);
        wall += vec3f(1.25, .64, .18) * hearth;
    }
    let lamp = exp(-dot(hit.xy - vec2f(0., .55), hit.xy - vec2f(0., .55)) * 3.5);
    let depthFade = mix(1., .52, saturate(hit.z / 1.4));
    let warm = (wall * .85 + vec3f(1.05, .58, .18) * (.35 + .85 * lamp)) * depthFade;
    // Wooden window mullions (crossbar) in front of the glass.
    let mullion = step(.91, abs(o.x)) + step(.91, abs(o.y)) + step(abs(o.x), .055) + step(abs(o.y), .055);
    let room = warm * max(litStrength, .04);
    return select(room, vec3f(.10, .055, .03) * (1. + .2 * litStrength), mullion > .5);
}

struct Paint {
    @location(0) color: vec4f,
    @builtin(sample_mask) samples: u32
}

@fragment fn painted(t: Object) -> Paint {
    var n = normalize(t.n);
    var pigment = t.color;
    let dist = length(t.p);
    let v = normalize(-t.p);
    let w = t.p + frame.eye.xyz;
    let matId = u32(t.props.z + .5);

    // Precompute derivatives in uniform control flow for anisotropic/mipmapped sampling inside branches.
    let uvDx = dpdx(t.pbrUv);
    let uvDy = dpdy(t.pbrUv);
    let wDx = dpdx(w);
    let wDy = dpdy(w);

    // Seamless world-space triplanar coordinates for solid PBR props without authored UVs.
    let useX = abs(n.x) > abs(n.z) && abs(n.y) <= .78;
    let useY = abs(n.y) > .78;
    let triScale = select(
        select(.42, .65, matId == MAT_TIMBER || matId == MAT_BARK || matId == MAT_ROOF),
        .32,
        matId == MAT_STONE || matId == MAT_ICE
    );
    let triUv = select(select(w.xy, w.zy, useX), w.xz, useY) * triScale;
    let triDx = select(select(wDx.xy, wDx.zy, useX), wDx.xz, useY) * triScale;
    let triDy = select(select(wDy.xy, wDy.zy, useX), wDy.xz, useY) * triScale;
    let hasAuthoredUv = abs(t.pbrUv.x) + abs(t.pbrUv.y) > 1e-5;
    let pbrCoord = select(triUv, t.pbrUv, hasAuthoredUv);
    let pbrGradX = select(triDx, uvDx, hasAuthoredUv);
    let pbrGradY = select(triDy, uvDy, hasAuthoredUv);

    var rough = clamp(.82 - t.surface.x * .62, .12, .94);
    var metallic = select(0., saturate((t.surface.x - .22) * 1.4), t.surface.x > .22);
    var baseAo = saturate(t.props.x);
    var collar = 0.;
    var iceGlow = vec3f(0.);
    var foliageTrans = 0.;
    var cardSnow = 0.;
    var windowCol = vec3f(0.);
    var isWindow = false;

    // Build an orthonormal tangent frame around `n` for tangent-space normal perturbation.
    let upRef = select(vec3f(0., 1., 0.), vec3f(1., 0., 0.), abs(n.y) > .94);
    let tanX = normalize(cross(upRef, n));
    let tanY = cross(n, tanX);

    if t.bill.z >= 0. {
        let w0 = t.fade.z;
        let w1 = t.fade.w;
        let w2 = max(1. - w0 - w1, 0.);
        let lp = u32(t.bill.w);
        let ua = clamp(t.uv.x, .01, .99) * .5;
        let lod = t.uv.y;
        let u0 = vec2f(ua, clamp(t.pbrUv.x, 0., 1.));
        let u1 = vec2f(ua, clamp(t.pbrUv.y, 0., 1.));
        let u2 = vec2f(ua, clamp(t.props.y, 0., 1.));
        let l0 = i32(lp & 255u);
        let l1 = i32((lp >> 8u) & 255u);
        let l2 = i32(lp >> 16u);
        var aSum = 0.;
        var rgbSum = vec3f(0.);
        var cw0 = 0.;
        var cw1 = 0.;
        var cw2 = 0.;
        if w0 > .01 {
            let a0 = textureSampleLevel(trees, treeSampler, u0, l0, lod);
            cw0 = w0 * a0.w;
            aSum += cw0;
            rgbSum += a0.rgb * cw0;
        }
        if w1 > .01 {
            let a1 = textureSampleLevel(trees, treeSampler, u1, l1, lod);
            cw1 = w1 * a1.w;
            aSum += cw1;
            rgbSum += a1.rgb * cw1;
        }
        if w2 > .01 {
            let a2 = textureSampleLevel(trees, treeSampler, u2, l2, lod);
            cw2 = w2 * a2.w;
            aSum += cw2;
            rgbSum += a2.rgb * cw2;
        }
        if aSum < .38 {
            discard;
        }
        // Only fetch normal/snow detail texels for opaque crown pixels that survive alpha test.
        var detSum = vec4f(0.);
        if cw0 > .001 {
            detSum += textureSampleLevel(trees, treeSampler, u0 + vec2f(.5, 0.), l0, lod) * cw0;
        }
        if cw1 > .001 {
            detSum += textureSampleLevel(trees, treeSampler, u1 + vec2f(.5, 0.), l1, lod) * cw1;
        }
        if cw2 > .001 {
            detSum += textureSampleLevel(trees, treeSampler, u2 + vec2f(.5, 0.), l2, lod) * cw2;
        }
        let invA = 1. / max(aSum, 1e-4);
        let impRgb = rgbSum * invA;
        let impDet = detSum * invA;
        let local = impDet.xyz * 2. - 1.;
        let crownAo = clamp(length(local), .45, 1.02);
        let xz = mat2x2f(t.bill.xy, vec2f(-t.bill.y, t.bill.x)) * local.xz;
        n = normalize(vec3f(xz.x, local.y, xz.y));
        pigment = impRgb;
        cardSnow = impDet.w * (1. - t.surface.y);
        foliageTrans = .38 * (1. - cardSnow * .85);
        rough = mix(.78, .56, cardSnow);
        baseAo *= crownAo;
    } else if matId == MAT_FOLIAGE {
        let layer = i32(clamp(round(t.props.y), 0., 3.));
        let fUv = clamp(t.pbrUv, vec2f(0.), vec2f(1.));
        let fLod = t.bill.w;
        let fa = foliageSample(t.pbrUv, layer, fLod);
        if fa.w < .38 {
            discard;
        }
        let fd = textureSampleLevel(foliageDetail, treeSampler, fUv, layer, fLod);
        // Two-sided normal flips toward the viewer so thin cards light naturally from both sides.
        if dot(n, v) < 0. {
            n = -n;
        }
        let tn = (fd.xy * 2. - 1.) * .55;
        n = normalize(n + tanX * tn.x + tanY * tn.y);
        pigment = fa.rgb * mix(vec3f(1.), t.color * 10., .18);
        cardSnow = fd.z * smoothstep(-.15, .55, n.y) * (1. - t.surface.y);
        foliageTrans = fd.w * (1. - cardSnow * .7);
        rough = mix(.78, .55, cardSnow);
        metallic = 0.;
    } else if matId == MAT_WINDOW {
        isWindow = true;
        let litStrength = t.surface.w;
        windowCol = interiorRoom(t.pbrUv, v, n, litStrength);
        rough = .05;
        metallic = 0.;
    } else if matId >= MAT_BARK && matId <= MAT_SNOW && t.surface.w == 0. {
        let layer = i32(matId - 1u);
        let aTex = textureSampleGrad(pbrAlbedo, pbrSampler, pbrCoord, layer, pbrGradX, pbrGradY);
        let dTex = textureSampleGrad(pbrDetail, pbrSampler, pbrCoord, layer, pbrGradX, pbrGradY);
        let near = 1. - smoothstep(55., 165., dist);
        // Modulate vertex tint by high-frequency procedural PBR texture albedo & micro-AO.
        pigment *= mix(vec3f(1.), aTex.rgb * 1.18, .72 * near + .28);
        baseAo *= mix(1., dTex.w, .75 * near + .25);
        rough = dTex.z;
        if t.props.y > .01 {
            rough = t.props.y;
        }
        let nStrength = select(.42, .62, matId == MAT_STONE || matId == MAT_BARK || matId == MAT_MASONRY) * (.35 + .65 * near);
        let tn = (dTex.xy * 2. - 1.) * nStrength;
        n = normalize(n + tanX * tn.x + tanY * tn.y);
        if matId == MAT_METAL {
            metallic = max(metallic, .78);
        } else if matId == MAT_ICE {
            metallic = 0.;
            rough = clamp(dTex.z, .08, .38);
            // Parallax internal glacial crack depth + Beer-Lambert cyan absorption.
            let pOff = vec2f(dot(v, tanX), dot(v, tanY)) * .12;
            let deepCrack = textureSampleGrad(pbrDetail, pbrSampler, pbrCoord + pOff, layer, pbrGradX, pbrGradY).z;
            iceGlow = vec3f(.045, .33, .56) * (.42 + .58 * saturate(n.y + .45)) * (1. + .35 * deepCrack);
        }
    }

    // Ground-contact snow collar and soft base occlusion where standing props meet the slope.
    if t.bill.z < 0. && t.surface.w == 0. && !isWindow && matId != MAT_FOLIAGE && t.uv.y > .25 && t.surface.z < .85 {
        let driftNoise = field(w.xz * 1.7).x - .5;
        let footH = t.props.w + driftNoise * .14;
        // Cabins and chairs hang metres below the point that carries them.
        let stands = smoothstep(-1.1, -.7, footH);
        baseAo *= mix(1., mix(.76, 1., smoothstep(-.05, .55, footH)), stands);
        if matId != MAT_ICE && metallic < .3 {
            collar = stands * (1. - smoothstep(-.04, .28, footH)) * .55 * (1. - smoothstep(60., 160., dist));
        }
    }

    let sun = frame.sun.xyz;
    let light = sunlight(t.p, n);
    let svf = terrainSky(t.p);
    let stuck = saturate(max(max(collar, cardSnow), t.surface.z * (.42 + n.y + .4 * noise(w.xz * 22.))));
    let dye = mix(pigment, vec3f(.94, .98, 1.), stuck);
    let effRough = mix(rough, .56, stuck);
    let effMetal = metallic * (1. - stuck);

    let ndv = max(dot(n, v), .02);
    let ndl = saturate(dot(n, sun));
    let wrapDiff = saturate(dot(n, sun) * .80 + .24);
    let h = normalize(sun + v);
    let ndh = saturate(dot(n, h));
    let vdh = saturate(dot(v, h));

    let f0 = mix(vec3f(.04), dye, effMetal);
    let specDirect = ggxSpec(ndv, max(ndl, .001), ndh, vdh, effRough, f0) * ndl;
    let r = reflect(-v, n);
    let envSpec = envReflect(r, effRough);
    let envDiff = envDiffuse(n);
    let fresnelIbl = f0 + (max(vec3f(1. - effRough), f0) - f0) * pow(1. - ndv, 5.);

    let ambBase = mix(vec3f(.235, .293, .46), frame.ambient.rgb, max(frame.sun.w, frame.head.w));
    // Floodlights are off by day.
    let emission = select(t.surface.w, 4. * frame.head.w, t.surface.w == 4.);
    let amb = mix(ambBase, envDiff * .72 + ambBase * .35, .58) * svf * baseAo;
    let lamps = warmLamps(t.p, n, 1. - effRough);

    var col: vec3f;
    if isWindow {
        // Glass reflects the alpine environment while revealing the 3D parallax interior room.
        let glassF = .05 + .95 * pow(1. - ndv, 4.);
        let sunGlint = ggxSpec(ndv, max(ndl, .001), ndh, vdh, .06, vec3f(.06)) * ndl * light;
        col = windowCol * (1. - glassF * .45)
            + (envSpec * svf * .85 + frame.direct.rgb * sunGlint) * glassF;
    } else {
        let kd = (1. - fresnelIbl) * (1. - effMetal);
        let directDiff = frame.direct.rgb * 1.15 * wrapDiff * light;
        // Backlit subsurface scattering for foliage cards & thin snow rims.
        let backSun = pow(saturate(dot(v, -sun)), 2.8);
        let foliageGlow = vec3f(.12, .28, .08) * foliageTrans * (frame.direct.rgb * (.18 + .82 * light) * backSun + amb * .45);
        let refractGlow = iceGlow * (1. - stuck) * (amb + frame.direct.rgb * (.22 + .78 * light) * pow(saturate(dot(v, -sun) * .5 + .5), 2.));
        col = dye * kd * (amb + directDiff + lamps + emission)
            + frame.direct.rgb * light * min(specDirect, vec3f(5.))
            + envSpec * fresnelIbl * svf * baseAo * mix(.55, 1.15, effMetal)
            + foliageGlow
            + refractGlow;
    }

    // Spare resolved alpha carries background coverage through MSAA.
    // The same haze as on the ground behind it.
    var hazed = air(t.p, col);
    if dist > 180. { hazed = mix(hazed, farAir(t.p, col), smoothstep(180., 510., dist)); }
    return Paint(vec4f(hazed, step(-1.5, t.bill.z)), coverage(t));
}
