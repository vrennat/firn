@group(2) @binding(0) var trees: texture_2d_array<f32>;
@group(2) @binding(1) var treeSampler: sampler;
@group(2) @binding(2) var pbrAlbedo: texture_2d_array<f32>;
@group(2) @binding(3) var pbrDetail: texture_2d_array<f32>;
@group(2) @binding(4) var foliageAlbedo: texture_2d_array<f32>;
@group(2) @binding(5) var foliageDetail: texture_2d_array<f32>;
@group(2) @binding(6) var pbrSampler: sampler;

// One plant that the skier touches or touched, from `branches.rs`.
struct Bent {
    // The foot, at the height of the skier. w: 1, or 0 at the end of the list.
    at: vec4f,
    // From the trunk to the skier; angle of the branches there, rad; way round, 1 or -1.
    turn: vec4f,
    // Where a small plant bends and how far, rad.
    lean: vec4f,
}
struct Lift {
    trunk: vec4f,
    toward: vec4f,
}
struct Branches {
    lifts: array<Lift, 2>,
    bent: array<Bent, 32>,
}
@group(2) @binding(7) var<uniform> branches: Branches;
struct Passenger {
    coat: vec4f,
    hat: vec4f,
}
@group(2) @binding(8) var<uniform> passengers: array<Passenger, 8>;
// Up to the first size, m, a plant bends over as a whole. From the second on only
// its branches move.
const SMALL = vec2f(2.5, 4.5);
// Height of the middle of the picture of a far tree and half its size, for a tree 1 high,
// as in `impostors.rs`.
const FAR_MIDDLE = .46;
const FAR_HALF = vec2f(.34, .58);
// Of the three pictures around a view, one that counts for less than this is left out, so
// that many trees need only two. The more is left out, the faster the rest has to change
// over as the skier passes, and from .25 on some of that could be seen.
const FAR_LEAST = .12;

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
const MAT_CABIN_GLASS = 11u;
// The last silhouette in foliageAlbedo, after the four sprays.
const BOUGH_SNOW = 4.;

struct Object {
    @invariant @builtin(position) pos: vec4f,
    @location(0) p: vec3f,
    @location(1) n: vec3f,
    @location(2) color: vec3f,
    @location(3) @interpolate(perspective, centroid) surface: vec4f,
    // Height above the foot and size, m.
    @location(4) uv: vec2f,
    @location(5) pbrUv: vec2f,
    // Baked light, roughness or kind of needles, material.
    @location(6) props: vec3f,
    // Whether it covers the background.
    @location(7) @interpolate(flat) covers: f32,
}

// The same for what is drawn once, without its depth before.
struct Once {
    @invariant @builtin(position) pos: vec4f,
    @location(0) p: vec3f,
    @location(1) n: vec3f,
    @location(2) color: vec3f,
    @location(3) @interpolate(perspective, centroid) surface: vec4f,
    @location(4) uv: vec2f,
    @location(5) pbrUv: vec2f,
    @location(6) props: vec3f,
    @location(7) @interpolate(flat) covers: f32,
    // First and last share of the samples.
    @location(8) @interpolate(flat) fade: vec2f,
}

// The same for the passes that only want the depth. Every number that goes from the corners
// to the pixels costs time, whether it is used or not.
struct Cut {
    @invariant @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    // First and last share of the samples.
    @location(1) @interpolate(flat) fade: vec2f,
    // Kind of needles, or below 0 for all that has no gaps.
    @location(2) @interpolate(flat) kind: f32,
}

// A far tree.
struct Far {
    @invariant @builtin(position) pos: vec4f,
    @location(0) p: vec3f,
    // How far across, and how far up in each of three pictures.
    @location(1) at: vec4f,
    // How much each picture counts, and how blurred they are.
    @location(2) @interpolate(flat) share: vec4f,
    @location(3) @interpolate(flat) fade: vec2f,
    // Of the first picture and of the corner across from it.
    @location(4) @interpolate(flat) layers: vec2i,
    // How the tree is turned, and how much of its snow has fallen.
    @location(5) @interpolate(flat) turn: vec3f,
    @location(6) wind: f32,
}

// Whether a shadow map is drawn. Those have no perspective.
fn forSun() -> bool {return frame.vp[3][3] > .5;}

// How many pixels a metre at `p` takes up.
fn pixelsPerMetre(p: vec3f) -> f32 {
    let up = length(vec3f(frame.vp[0].y, frame.vp[1].y, frame.vp[2].y));
    return up * select(.5 * frame.viewport.y / max(length(p), 1.), 768., forSun());
}

// Which of the smaller copies of a picture to take if each pixel covers so many of its
// points. Always the next larger one: sampled between points it is as smooth, and sharper.
fn blurOf(points: f32, most: f32) -> f32 {
    return clamp(floor(log2(max(points, 1.))), 0., most);
}

// How much a tree is foreshortened in the picture in a corner of the grid, see `from` in
// `impostors.rs`: 1 on the horizon and less from above.
fn upright(corner: vec2f) -> f32 {
    let at = corner / 3.5 - 1.;
    let flat = .5 * vec2f(at.x + at.y, at.x - at.y);
    return length(flat) / length(vec3f(flat, 1. - abs(flat.x) - abs(flat.y)));
}

// Rise per metre east and south, packed into one number. 0 is level.
fn slopeOf(packed: f32) -> vec2f {
    let east = floor(packed / 2048.);
    return select(vec2f(0.), (vec2f(east, packed - east * 2048.) - 1024.) / 256., packed > 0.);
}

struct Corner {
    @location(0) pos: vec3f,
    @location(1) n: vec3f,
    @location(2) color: vec4f,
    @location(6) uv: vec2f,
    // Baked light, how loose it is, material, and roughness or kind of needles, or for the
    // snow on a bough how much higher the wood is, below 0.
    @location(7) props: vec4f,
}
struct Copy {
    @location(3) origin: vec4f,
    @location(4) axis: vec4f,
    @location(5) atlas: vec4f,
}
struct Placed {
    p: vec3f,
    n: vec3f,
    // Height above the foot.
    high: f32,
    // How much of the snow on it has fallen.
    bare: f32,
}

// Where a corner of a mesh is, with wind, skiers and the slope that it stands on.
fn placed(corner: Corner, copy: Copy) -> Placed {
    let pos = corner.pos;
    let n = corner.n;
    let origin = copy.origin;
    let axis = copy.axis;
    let atlas = copy.atlas;
    let rot = mat2x2f(axis.xy, vec2f(-axis.y, axis.x));
    if atlas.y < 0. {
        if atlas.y == -1. {
            let p = origin.xyz + pos;
            // The shadow keeps its own texel width. On screen use depth,
            // not radial distance, so ropes don't swell at the sides.
            var radius = max(.03, .75 / pixelsPerMetre(p));
            if !forSun() {
                let pixel = 2. * straight(p).w * length(frame.inverse[1].xyz) * frame.viewport.w;
                let range = length(p) / atlas.w;
                let width = mix(.70, .43, smoothstep(.04, .65, range));
                radius = max(.03, width * pixel) * (1. - smoothstep(.88, 1., range));
            }
            return Placed(p + n * (radius - .03), n, pos.y, 0.);
        }
        if atlas.y == -3. {
            // Each half of a roller bank pivots about the cable at the tower.
            // The arm stays fixed. Only the buried foot extends into the snow.
            var p = pos;
            var normal = n;
            if corner.props.y > 0. {
                let s = select(atlas.x, atlas.w, pos.z > 0.);
                let c = sqrt(max(0., 1. - s*s));
                let pitch = mat2x2f(c, -s, s, c);
                let pivot = vec2f(18., 0.);
                p = vec3f(pos.x, pivot + pitch * (pos.yz - pivot));
                normal = vec3f(n.x, pitch * n.yz);
            }
            let foot = select(0., atlas.z, pos.y < 0.);
            let at = rot * p.xz;
            let dir = rot * normal.xz;
            return Placed(origin.xyz + vec3f(at.x, p.y, at.y) * origin.w + vec3f(0., foot, 0.),
                          vec3f(dir.x, normal.y, dir.y), p.y * origin.w, 0.);
        }
        // Moving gondola. The grip and top of the hanger follow the haul rope.
        // The rest stays upright and turns with the car (Scenery::hang).
        let up = vec3f(0., 1., 0.);
        var anchor = origin.xyz;
        var basis = mat3x3f(vec3f(axis.x, 0., axis.y), up, vec3f(-axis.y, 0., axis.x));
        if pos.y > -.5 {
            let along = atlas.xzw;
            let side = normalize(cross(up, along));
            basis = mat3x3f(side, cross(along, side), along);
            // origin.w is the grip height above the roof at y = -2 m.
            anchor.y += origin.w - 2.;
        }
        // No part of a suspended car gets the snow collar of a post at ground level.
        return Placed(anchor + basis * pos, basis * n, 1., 0.);
    }
    var localPos = pos;
    let windVec = frame.look.yz;
    let windSpeed = length(windVec);
    let blows = gust(origin.xz);
    var bareAmount = max(atlas.z, 0.);
    var xz = rot * localPos.xz;
    let bend = .75 + .14 * min(windSpeed * blows, 24.);
    let phase = select(atlas.w, axis.x * 3.1 + axis.y * 5.4, atlas.y == 1.);
    let osc = sin(frame.eye.w * (1.52 + .06 * min(windSpeed, 15.)) + phase + pos.y)
        + .35 * sin(frame.eye.w * 3.1 + phase * 1.9 + pos.y * 2.1);
    let h2 = max(0., pos.y) * max(0., pos.y);
    var flex = corner.props.y;
    var normal = n;
    if flex > 1. {
        let hinge = u32(flex);
        flex = f32(hinge & 31u) / 31.;
        // The full load already hangs low in the mesh.
        var held = branches.lifts[0];
        let other = branches.lifts[1];
        if other.trunk.w > .001 && distance(origin.xz, other.trunk.xz) < .1 {
            held = other;
        }
        let load = held.trunk;
        let lifting = load.w > .001 && distance(origin.xz, load.xz) < .1;
        if atlas.z > 0. || lifting {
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
            // The snow gets narrow and sinks into the branch as it falls. The wood and
            // the needles stay.
            if u32(corner.props.z) == MAT_SNOW {
                let gone = saturate(bareAmount);
                xz -= (xz - dir*dot(xz,dir)) * gone;
                localPos.y += corner.props.w * gone;
            }
            var angle = bareAmount*.15;
            if lifting {
                // The whole bough pivots at the trunk, snow and all. Only
                // branches on the skier's side, near the shoulders, yield.
                let across = dot(dir, held.toward.xz);
                let level = origin.y + root * origin.w - load.y;
                let here = smoothstep(.04, .72, across) * smoothstep(-1.48, -.85, level);
                let lift = 1.05 - .38 * smoothstep(-.35, .65, level);
                angle += lift * load.w * here * (1. - smoothstep(.49, 1.48, level));
            }
            let c = cos(angle);
            let s = sin(angle);
            let v = vec2f(dot(xz, dir), localPos.y - root);
            xz += dir * ((c-1.)*v.x - s*v.y);
            localPos.y = root + s*v.x + c*v.y;
            let side = dot(n.xz, radial);
            let flat = n.xz + radial*((c-1.)*side - s*n.y);
            normal = vec3f(flat.x,s*side+c*n.y,flat.y);
        }
    } else if atlas.z >= 2. && corner.color.w == 1. {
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
            let b = branches.bent[i];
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
    var normalOut = vec3f(flat.x, normal.y, flat.y);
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
    var p = origin.xyz + stands * origin.w;
    // What stands on a slope goes on below its foot as far as the snow falls away.
    // Corners a hair below the foot go a part of the way: see STEPS in models/stone.rs.
    if atlas.z < 0. { p.y += atlas.z * saturate(-pos.y * 1e5); }
    // What lies there follows it. Only it has a slope and does not sway.
    if atlas.y == 0. { p.y += dot(p.xz - origin.xz, slopeOf(atlas.w)); }
    return Placed(p, normalOut, localPos.y * origin.w, bareAmount);
}

// Hinged spruce snow uses its fourth attribute for the drop back to the
// wood in placed(). Stone pine caps carry the same mask directly.
fn boughSnow(corner: Corner) -> bool {
    return u32(corner.props.z) == MAT_SNOW && (corner.props.y > 1. || corner.props.w == BOUGH_SNOW);
}

@vertex fn propCut(corner: Corner, copy: Copy) -> Cut {
    // A dwarf pine lies along the slope. Its snow pillows and wood are
    // solid meshes, unlike the cutout needles around them.
    let dwarf = copy.atlas.x == -2. && copy.atlas.y == 0.;
    let cap = copy.atlas.y == 1. && u32(corner.props.z) == MAT_SNOW;
    let solid = select(-1., -2., dwarf || cap);
    let spray = select(solid, corner.props.w, u32(corner.props.z) == MAT_FOLIAGE);
    let kind = select(spray, BOUGH_SNOW, boughSnow(corner));
    let at = placed(corner, copy);
    var p = at.p;
    if forSun() && kind < 0. {
        // A pole thinner than a point of the map would leave the shadow of its flag alone.
        p += at.n * (.5 / pixelsPerMetre(p));
    }
    return Cut(onScreen(p), corner.uv, copy.axis.zw, kind);
}

// Snow driven into the outer needles clings to the windward face.
// Use the mean wind so a gust cannot repaint the tree. A shaken
// branch loses its coating along with the loose snow on top.
fn windCoat(wind: f32, bare: f32) -> f32 {
    let load = 1. - bare;
    return smoothstep(2.5, 9., wind) * min(7. * load, .74 + .26 * load);
}

fn object(corner: Corner, copy: Copy) -> Object {
    let at = placed(corner, copy);
    let color = corner.color;
    let bare = saturate(at.bare) * step(.85, color.w);
    let tint = mix(color.rgb, vec3f(.012, .074, .056), bare);
    // From 2 up it is not snow that lies on it but how much it shines.
    let metal = color.w >= 2.;
    let snow = select(max(color.w, 0.) * (1. - bare), 0., metal);
    var shine = select(.065, color.w - 2., metal);
    if u32(corner.props.z) == MAT_FOLIAGE {
        // Needles never use metallic sheen. Their two-sided normals face
        // the eye, so take exposure from the unswayed crown instead.
        let axis = copy.axis.xy;
        let radial = mat2x2f(axis, vec2f(-axis.y, axis.x)) * corner.pos.xz;
        let wind = dot(-frame.look.yz, radial) / max(.035, length(radial));
        shine = select(0., windCoat(wind, saturate(at.bare)), corner.props.y > 1.);
    }
    var o = Object(
        onScreen(at.p),
        at.p,
        at.n,
        tint,
        vec4f(shine, saturate(at.bare), snow, max(-color.w, 0.)),
        vec2f(at.high, copy.origin.w),
        corner.uv,
        vec3f(corner.props.x, select(corner.props.w, BOUGH_SNOW, boughSnow(corner)), corner.props.z),
        step(-1.5, copy.atlas.x),
    );
    // Only the moving groomer has power. Lens tags are set in models/groomer.rs.
    if copy.atlas.y == 0. && copy.atlas.z > 0. && u32(corner.props.z) == MAT_PLAIN {
        if corner.props.w == -1. { o.surface.w = 5.; }
        if corner.props.w == -2. { o.surface.w = 12. * copy.atlas.z; }
    }
    if u32(corner.props.z) == MAT_CABIN_GLASS && copy.atlas.y <= -4. {
        // Cabin windows have no bark texture, snow load or roughness override.
        // Pass the point on the pane, the car's rotation and the party number.
        o.uv = copy.axis.xy;
        o.pbrUv = corner.pos.xz;
        o.props.y = corner.pos.y;
        o.surface.y = -copy.atlas.y - 3.;
    }
    return o;
}

@vertex fn prop(corner: Corner, copy: Copy) -> Object {return object(corner, copy);}

@vertex fn propOnce(corner: Corner, copy: Copy) -> Once {
    let o = object(corner, copy);
    return Once(o.pos, o.p, o.n, o.color, o.surface, o.uv, o.pbrUv, o.props, o.covers, copy.axis.zw);
}

@vertex fn far(@location(0) pos: vec3f, @location(6) uv: vec2f, copy: Copy) -> Far {
    let origin = copy.origin;
    let axis = copy.axis;
    // Turned to the camera, or to the sun for a shadow as wide as the tree.
    let middle = origin.xyz + vec3f(0., FAR_MIDDLE * origin.w, 0.);
    let toward = normalize(select(-middle, frame.sun.xyz, forSun()));
    let dir = normalize(vec3f(toward.x, max(toward.y, 0.), toward.z));
    let right = normalize(vec3f(dir.z + 1e-5, 0., -dir.x));
    let up = cross(dir, right);
    let half = pos.xy * FAR_HALF * origin.w;
    let p = middle + right * half.x + up * half.y;

    // Where that is on the grid of pictures, and the three corners around it.
    let seen = vec3f(dot(dir.xz, axis.xy), dir.y, dot(dir.xz, vec2f(-axis.y, axis.x)));
    let flat = seen.xz / (abs(seen.x) + seen.y + abs(seen.z));
    let at = saturate(.5 * vec2f(flat.x + flat.y, flat.x - flat.y) + .5) * 7.;
    let base = min(floor(at), vec2f(6.));
    let f = at - base;
    let beyond = f.x + f.y > 1.;
    let across = base + select(0., 1., beyond);
    var w = vec3f(abs(1. - f.x - f.y), select(f, 1. - f.yx, beyond));
    let most = max(w.x, max(w.y, w.z));
    w = select(max(w - FAR_LEAST, vec3f(0.)), step(vec3f(most), w), forSun());

    // Each was taken from a little higher or lower. Stretched to the same height they
    // have the tip and the foot in the same place.
    let tall = vec3f(upright(across), upright(base + vec2f(1., 0.)), upright(base + vec2f(0., 1.)));
    let rows = .5 + (uv.y - .5) * clamp(tall / max(up.y, .35), vec3f(.72), vec3f(1.38));
    let blur = blurOf(128. / (2. * FAR_HALF.y * origin.w * pixelsPerMetre(middle)), 4.);
    let first = i32(64. * copy.atlas.x + 8. * base.y + base.x);
    return Far(
        onScreen(p),
        p,
        vec4f(uv.x, rows),
        vec4f(w / (w.x + w.y + w.z), blur),
        axis.zw,
        vec2i(first, first + select(0, 9, beyond)),
        vec3f(axis.xy, saturate(copy.atlas.z)),
        // Approximate the round crown across the flat picture. The front
        // faces the eye, the sides turn toward either end of the card.
        dot(-frame.look.yz, .7 * dir.xz + 2.35 * pos.x * right.xz),
    );
}

// A far tree out of the pictures nearest to the view: colour and cover, or with `part` .5
// what is in their right half. See `Point` in `impostors.rs`.
fn farTree(t: Far, part: f32) -> vec4f {
    let across = .5 * clamp(t.at.x, .01, .99) + part;
    let layers = vec3i(t.layers.y, t.layers.x + vec2i(1, 8));
    var sum = vec4f(0.);
    for (var i = 0; i < 3; i++) {
        if t.share[i] > 0. {
            sum += t.share[i] * textureSampleLevel(trees, treeSampler, vec2f(across, t.at[i + 1]), layers[i], t.share.w);
        }
    }
    return sum;
}

// The first so many of the four samples of a pixel. The first two hold the only one of a
// shadow map, which is in from half a pixel on.
const SAMPLES = array<u32, 5>(0u, 4u, 5u, 13u, 15u);

// Give both sides of a tree transition the same threshold at each pixel.
// Spreading the four sample changes over the crown avoids a whole tier
// changing at once. The last transition shares this pattern with range.wgsl.
fn coverage(fade: vec2f, threshold: f32) -> u32 {
    let steps = min(vec2u(floor(saturate(fade) * 4. + threshold)), vec2u(4));
    let samples = SAMPLES;
    return samples[steps.y] ^ samples[steps.x];
}

fn treeCoverage(fade: vec2f, pixel: vec2f) -> u32 {
    if fade.x == 0. && fade.y == 1. { return 15u; }
    return coverage(fade, ign(floor(pixel)));
}

// How blurred a spray of needles is at a pixel that is so large on it. By the area, so that
// a spray seen edge on is neither lost nor a bar.
fn needleBlur(dx: vec2f, dy: vec2f) -> f32 {
    return blurOf(256. * sqrt(abs(determinant(mat2x2f(dx, dy)))), 5.);
}

// Where the four samples of a pixel are, in pixels from its middle.
const SPOTS = array<vec2f, 4>(vec2f(-.125, -.375), vec2f(.375, -.125), vec2f(-.375, .125), vec2f(.125, .375));

// Which samples of a pixel are on needles and not in a gap between them. `dx` and `dy` are
// how far it is to the next pixel.
fn needles(kind: f32, uv: vec2f, dx: vec2f, dy: vec2f) -> u32 {
    let spots = SPOTS;
    let blur = needleBlur(dx, dy);
    var found = 0u;
    for (var i = 0u; i < 4u; i++) {
        let at = uv + dx * spots[i].x + dy * spots[i].y;
        found |= u32(textureSampleLevel(foliageAlbedo, treeSampler, at, i32(kind), blur).w >= .38) << i;
    }
    return found;
}

// The same for the picture of a far tree, from how fast its edge runs past the pixel.
fn edged(cover: f32, wide: f32) -> u32 {
    let samples = SAMPLES;
    return samples[u32(round(4. * saturate((cover - .38) / max(1.7 * wide, .02) + .5)))];
}

@fragment fn mask(t: Cut) -> @builtin(sample_mask) u32 {
    let dx = dpdx(t.uv);
    let dy = dpdy(t.uv);
    if t.kind == -2. && t.pos.w > .6 && !forSun() {
        // The camera can pass through a solid cap after the needles have
        // cleared. Lose the last few samples before it fills the lens.
        return treeCoverage(t.fade * smoothstep(.95, 1.65, 1. / t.pos.w), t.pos.xy);
    }
    if t.kind < 0. {
        return coverage(t.fade, .5);
    }
    // A tip can cross the skier long before its trunk does. Thin just
    // the needles and their snow in that sight line. Keep the whole
    // branch for the sun and the approaching trunk for steering.
    var fade = t.fade;
    let rider = frame.sight;
    if t.pos.w * max(1., rider.z) > 1. && !forSun() {
        let depth = 1. / t.pos.w;
        let offset = (t.pos.xy - rider.xy * frame.viewport.xy) * (frame.viewport.w * rider.w);
        let body = offset * vec2f(1., .65);
        let crossed = smoothstep(0., .48, rider.z - depth) * (1. - smoothstep(.16, .96, dot(body, body)));
        let chase = (1. - frame.shot.x) * (1. - smoothstep(8., 12., rider.z));
        // A single tip can fill the entire lens just before it clips.
        fade *= min(smoothstep(.52, 1., depth), 1. - crossed * chase);
    }
    return treeCoverage(fade, t.pos.xy) & needles(t.kind, t.uv, dx, dy);
}

@fragment fn maskFar(t: Far) -> @builtin(sample_mask) u32 {
    let cover = farTree(t, 0.).w;
    return treeCoverage(t.fade, t.pos.xy) & edged(cover, fwidth(cover));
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
fn interiorRoom(uv: vec2f, viewDir: vec3f, n: vec3f, litStrength: f32, worldPos: vec3f) -> vec3f {
    let upRef = select(vec3f(0., 1., 0.), vec3f(1., 0., 0.), abs(n.y) > .95);
    let right = normalize(cross(upRef, n));
    let up = cross(n, right);
    // Per-window variation from coarse world cell so adjacent rooms read organically distinct.
    let roomSeed = fract(sin(dot(floor(worldPos * .55), vec3f(12.9898, 78.233, 37.719))) * 43758.5453);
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
    let wall_tex = .82 + .18 * sin(hit.y * 14. + hit.x * 3. + roomSeed * 6.28);
    // Warm timber cabin walls, dark rafters, and cozy un-clipped hearth glow on back wall.
    var wall = vec3f(.28, .15, .07) * wall_tex;
    if isFloor { wall = vec3f(.16, .09, .04); }
    if isCeil {
        let rafter = .78 + .22 * smoothstep(-.2, .2, sin(hit.x * 10.));
        wall = vec3f(.20, .11, .05) * rafter;
    }
    let lampX = (roomSeed - .5) * .65;
    if isBack {
        let hearth = exp(-dot(hit.xy - vec2f(-lampX * .6, -.22), hit.xy - vec2f(-lampX * .6, -.22)) * 3.0);
        wall += vec3f(.95, .44, .12) * hearth * (.7 + .5 * roomSeed);
    }
    let lamp = exp(-dot(hit.xy - vec2f(lampX, .46), hit.xy - vec2f(lampX, .46)) * 4.2);
    let depthFade = mix(1., .46, saturate(hit.z / 1.4));
    let warm = (wall * .82 + vec3f(.88, .44, .13) * (.20 + .62 * lamp)) * depthFade;
    // Subtle warm linen drape shadow near upper corners on some rooms.
    let drape = smoothstep(.58, .96, abs(o.x) + max(o.y, 0.) * .25) * step(.45, roomSeed);
    let edge = smoothstep(1., .84, abs(o.x)) * smoothstep(1., .84, abs(o.y));
    let sashShadow = (.45 + .55 * edge) * (1. - .38 * drape);
    // By day, interiors read warmly through reflective alpine glass without clipping to neon yellow;
    // at dusk and night they glow richly out onto the snow.
    let day = saturate(frame.sun.w);
    let roomGain = mix(1.0, .38, day) * (.82 + .34 * roomSeed);
    let glow = select(.035, max(litStrength * .45, .35) * roomGain, litStrength > .1);
    return warm * glow * sashShadow;
}

struct Surface {
    p: vec3f,
    n: vec3f,
    color: vec3f,
    rough: f32,
    metal: f32,
    // How much light reaches it.
    open: f32,
    // How much snow lies on it.
    snow: f32,
    // Light of its own.
    glow: f32,
    // How much light shines through, and the light in blue ice.
    through: f32,
    ice: vec3f,
    // The room behind a window.
    room: vec3f,
    window: bool,
}

fn lit(s: Surface, bank: f32) -> vec3f {
    let n = s.n;
    let v = normalize(-s.p);
    let dist = length(s.p);
    let sun = frame.sun.xyz;
    let light = sunlight(s.p, n);
    let svf = terrainSky(s.p);
    let dye = mix(s.color, vec3f(.94, .98, 1.), s.snow);
    let effRough = mix(s.rough, .56, s.snow);
    let effMetal = s.metal * (1. - s.snow);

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
    let amb = mix(ambBase, envDiff * .72 + ambBase * .35, .58) * svf * s.open;
    let lamps = warmLamps(s.p, n, 1. - effRough);

    var col: vec3f;
    if s.window {
        // Layered alpine glazing: crisp Fresnel sky/mountain reflection over the recessed parallax room.
        let glassF = .12 + .88 * pow(1. - ndv, 3.6);
        let sunGlint = ggxSpec(ndv, max(ndl, .001), ndh, vdh, .05, vec3f(.08)) * ndl * light;
        let skyRefl = envSpec * svf * .95 + vec3f(.04, .06, .09) * amb;
        col = s.room * (1. - glassF * .62)
            + (skyRefl + frame.direct.rgb * sunGlint * 1.35) * glassF;
    } else {
        let kd = (1. - fresnelIbl) * (1. - effMetal);
        let directDiff = frame.direct.rgb * 1.15 * wrapDiff * light;
        // Backlit subsurface scattering for foliage cards & thin snow rims.
        let backSun = pow(saturate(dot(v, -sun)), 2.8);
        // Thin needle tips transmit warmer sunlight, deep growth stays cool.
        let foliageGlow = vec3f(.22, .29, .084) * s.through * s.open
            * (frame.direct.rgb * (.13 + .87 * light) * backSun + amb * .18);
        let refractGlow = s.ice * (1. - s.snow) * (amb + frame.direct.rgb * (.22 + .78 * light) * pow(saturate(dot(v, -sun) * .5 + .5), 2.));
        col = dye * kd * (amb + directDiff + lamps + s.glow)
            + frame.direct.rgb * light * min(specDirect, vec3f(5.))
            + envSpec * fresnelIbl * svf * s.open * mix(.55, 1.15, effMetal)
            + foliageGlow
            + refractGlow;
    }

    // Carry the slope's diffuse light across the join. A snow bank
    // lit as a vertical wall leaves a bright stripe in low sun.
    if bank > 0. {
        let sky = frame.ambient.rgb * svf * skyOn(n)
            + vec3f(.072,.071,.063) * (1. - light) * (.58 + .42 * n.y) * sunshine();
        let glow = frame.direct.rgb * light * sunOn(dot(n, sun));
        let facing = 1. + light * clamp(.24 * dot(n.xz, sun.xz), -.12, .10);
        col = mix(col, vec3f(.89,.972,1.) * (sky + glow + lamps) * facing, bank);
    }
    // The same haze as on the ground behind it.
    var hazed = air(s.p, col);
    if dist > 180. { hazed = mix(hazed, farAir(s.p, col), smoothstep(180., 510., dist)); }
    return hazed;
}

// The mullions and glass are still the outer cabin mesh. Trace just the
// clothed upper bodies visible above the sill, in metres inside that car.
fn cabinHit(origin: vec3f, ray: vec3f, radius: vec3f) -> f32 {
    let p = origin / radius;
    let v = ray / radius;
    let a = dot(v, v);
    let b = dot(p, v);
    let d = b * b - a * (dot(p, p) - 1.);
    return select(8., (-b - sqrt(max(d, 0.))) / a, b < 0. && d >= 0.);
}

fn throughCabin(t: Object, v: vec3f, dist: f32) -> vec3f {
    let xz = transpose(mat2x2f(t.uv, vec2f(-t.uv.y, t.uv.x))) * -v.xz;
    let ray = vec3f(xz.x, -v.y, xz.y);
    let pane = vec3f(t.pbrUv.x, t.props.y, t.pbrUv.y);
    let first = 4u * u32(round(t.surface.y - 1.));
    var closest = 8.;
    var dye = t.color;
    for (var i = 0u; i < 4u; i++) {
        let kit = passengers[first + i];
        let side = select(-1., 1., (i & 1u) != 0u);
        let row = select(-1., 1., i > 1u);
        let neck = vec3f(.45 * side, -3.15 + kit.coat.w, .66 * row);
        let width = .215 + kit.hat.w;
        let coat = pane - neck + vec3f(0., .32, -.035 * row);
        let body = cabinHit(coat, ray, vec3f(width + .028, .38, .167));
        if body < closest {
            closest = body;
            let height = coat.y + body * ray.y;
            dye = kit.coat.rgb * (.34 + .70 * height);
        }
        // Elbows angle into the lap. The nearest sleeve on each side
        // catches light from the adjacent pane.
        for (var arm = -1.; arm <= 1.; arm += 2.) {
            let lean = vec3f(arm * .10, 0., -row * .32);
            var sleeve = pane - neck + vec3f(-arm * (width - .017), .27, .035 * row);
            sleeve += lean * sleeve.y;
            let dir = ray + lean * ray.y;
            let hit = cabinHit(sleeve, dir, vec3f(.091, .232, .108));
            if hit < closest {
                closest = hit;
                let point = sleeve + dir * hit;
                dye = kit.coat.rgb * (.47 + .83 * point.y) + .018 * (point.x * arm * 9. + 1.);
            }
        }
        let helmet = pane - neck - vec3f(-.022 * side, .137, -.078 * row);
        let head = cabinHit(helmet, ray, vec3f(.124, .155, .143));
        if head < closest {
            closest = head;
            let point = helmet + head * ray;
            let front = -point.z * row + point.x * side * (.18 + row * .37);
            let brim = point.y + .012 + .12 * front;
            dye = kit.hat.rgb * (.33 + 1.7 * point.y) + .055 * max(0., point.y * 6.);
            if brim < -.042 { dye = vec3f(.013, .023, .039); }
            if abs(brim) < .038 && front > .069 {
                dye = mix(vec3f(.04, .071, .089), vec3f(.32, .40, .48), smoothstep(.0, .038, brim));
            }
        }
    }
    let tinted = vec3f(.012, .023, .038) + dye * vec3f(.76, .91, 1.);
    let fade = (1. - smoothstep(55., 105., dist)) * smoothstep(.08, .45, dot(t.n, v));
    return mix(t.color, tinted, select(0., fade, closest < 8.));
}

// The 80 cm terrain grid reaches well beyond the nearest blocks. Follow
// its height and grade, even where the rock spans several metres of rise.
@group(0) @binding(1) var hillside: texture_2d_array<f32>;
fn footOfRock(xz: vec2f) -> vec3f {
    let level = select(5, 4, frame.levels[4].z > 0.);
    let ring = frame.levels[level];
    let cell = (xz - .025) / ring.z;
    let i = vec2i(floor(cell));
    let f = fract(cell);
    let a = mix(textureLoad(hillside, i & vec2i(127), level, 0).xyz,
                textureLoad(hillside, (i + vec2i(1, 0)) & vec2i(127), level, 0).xyz, f.x);
    let b = mix(textureLoad(hillside, (i + vec2i(0, 1)) & vec2i(127), level, 0).xyz,
                textureLoad(hillside, (i + 1) & vec2i(127), level, 0).xyz, f.x);
    return mix(a, b, f.y) + vec3f(ring.w, 0., 0.);
}

fn paint(t: Object) -> vec4f {
    var n = normalize(t.n);
    var pigment = t.color;
    let dist = length(t.p);
    let v = normalize(-t.p);
    let w = t.p + frame.eye.xyz;
    let matId = u32(t.props.z + .5);

    // Precompute derivatives in uniform control flow for anisotropic sampling inside branches.
    let uvDx = dpdx(t.pbrUv);
    let uvDy = dpdy(t.pbrUv);
    let wDx = dpdx(w);
    let wDy = dpdy(w);

    // On a slope what is below the foot of a rock is drawn down to the snow, and a level
    // face becomes a wall. Light and texture follow the face as it is drawn.
    if matId == MAT_STONE || matId == MAT_ICE || (matId == MAT_SNOW && t.props.y <= 3.5) {
        let face = cross(wDx, wDy);
        let drawn = face / max(length(face), 1e-12);
        if abs(dot(drawn, n)) < .6 {
            n = drawn * select(-1., 1., dot(drawn, v) > 0.);
        }
    }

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
    var bank = 0.;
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

    if matId == MAT_FOLIAGE {
        let layer = i32(round(t.props.y));
        let blur = needleBlur(uvDx, uvDy);
        let fa = textureSampleLevel(foliageAlbedo, treeSampler, t.pbrUv, layer, blur);
        let fd = textureSampleLevel(foliageDetail, treeSampler, t.pbrUv, layer, blur);
        // Two-sided normal flips toward the viewer so thin cards light naturally from both sides.
        if dot(n, v) < 0. {
            n = -n;
        }
        let tn = (fd.xy * 2. - 1.) * .55;
        n = normalize(n + tanX * tn.x + tanY * tn.y);
        // The sun hardly comes to what is deep in the crown.
        let deep = smoothstep(0., .4, baseAo);
        pigment = fa.rgb * mix(vec3f(1.), t.color * 10., .18) * deep;
        let top = fd.z * smoothstep(-.15, .55, n.y) * (1. - t.surface.y);
        let coat = t.surface.x * (.72 + .28 * fd.z) * deep;
        cardSnow = max(top, coat);
        foliageTrans = fd.w * (1. - cardSnow * .7) * deep * deep;
        if layer < 3 {
            // The sheen of a continuous flat card overwhelms fine sprays at grazing angles.
            baseAo *= .72 + .28 * fd.w;
        }
        // The outside of a coated spray sees more sky than its interior.
        baseAo = mix(baseAo, .92, coat);
        rough = mix(.78, .55, cardSnow);
        metallic = 0.;
    } else if matId == MAT_SNOW && t.props.y > 3.5 {
        let blur = needleBlur(uvDx, uvDy);
        let drift = textureSampleLevel(foliageAlbedo, treeSampler, t.pbrUv, i32(BOUGH_SNOW), blur);
        // Derive the two axes from the moving bough, including its roll.
        let orient = sign(uvDx.x * uvDy.y - uvDy.x * uvDx.y);
        let alongU = (wDx * uvDy.y - wDy * uvDx.y) * orient;
        let alongV = (wDy * uvDx.x - wDx * uvDy.x) * orient;
        let ripple = drift.xy * 2. - 1.;
        let bump = ripple.x * alongU / max(length(alongU), 1e-8)
                 + ripple.y * alongV / max(length(alongV), 1e-8);
        n = normalize(n + .63 * bump);
        baseAo *= drift.b;
        // Light scatters through the thin lip, but the branch core
        // and the needles under it still block the sun.
        let rim = smoothstep(.10, .36, abs(t.pbrUv.x - .5));
        iceGlow = vec3f(.46, .37, .23) * rim * baseAo
            * smoothstep(-.2, .4, n.y) * rakingLight();
        rough = .69;
    } else if matId == MAT_CABIN_GLASS && t.surface.y > .5 && dist < 105. {
        pigment = throughCabin(t, v, dist);
    } else if matId == MAT_WINDOW {
        isWindow = true;
        let litStrength = t.surface.w;
        windowCol = interiorRoom(t.pbrUv, v, n, litStrength, w);
        rough = .05;
        metallic = 0.;
    } else if matId == MAT_STONE && t.surface.w == 0. {
        // Even a detached block has the grain of the wall. Follow the
        // bedding height across the upright faces of all its pieces.
        let axis = select(vec3f(1., 0., 0.), vec3f(0., 0., 1.), useX);
        let at = vec2f(dot(w, axis) + select(0., 311., useX), dot(w, BED));
        let ax = vec2f(dot(wDx, axis), dot(wDx, BED));
        let ay = vec2f(dot(wDy, axis), dot(wDy, BED));
        let slab = sheet(CRAG, 46., at, ax, ay);
        let grain = sheet(CRAG, 6.7, at, ax, ay);
        var rise = .58 * slab.xy + .31 * grain.xy;
        let granite = t.props.y < 0.;
        let close = 1. - smoothstep(15., 32., dist);
        let face = n;
        var hollow = -.30 * slab.z - .25 * grain.z;
        if granite && close > 0. {
            // Separate the small mineral grains from the long joints.
            // Keep relief legible in shade where direct light is missing.
            let grit = sheet(CRAG, 1.73, at, ax, ay);
            let fleck = sheet(GRAIN, .86, at, ax, ay);
            rise += (.48 * grit.xy + .36 * fleck.xy) * close;
            hollow -= .063 * grit.z;
            pigment *= clamp(1. + (.61 * grit.w + .41 * fleck.z) * close, .28, 1.7);
        }
        let slope = axis * rise.x + BED * rise.y;
        n = normalize(n - slope + n * dot(n, slope));
        pigment *= clamp(.94 + .71 * slab.w + .54 * grain.w, .21, 1.52);
        if granite {
            pigment *= clamp(1. + .69 * (n.y - face.y), .56, 1.36);
            let lip = t.pbrUv.x * t.uv.y;
            let load = .048 + .52 * hollow + .12 * n.y;
            collar = smoothstep(-.031, .041, load - lip);
            n = normalize(mix(n, vec3f(0., 1., 0.), .77 * collar));
            let r = max(abs(w.x - frame.clipCentre.x), abs(w.z - frame.clipCentre.y));
            if r < 42. && frame.levels[5].z > 0. {
                let hill = footOfRock(w.xz);
                let gap = t.p.y - hill.x;
                let uphill = saturate(dot(face.xz, hill.yz));
                let pack = clamp(.16 + .24 * uphill + 1.38 * hollow, .01, .61);
                bank = (1. - smoothstep(pack - .085, pack + .06, gap))
                    * (1. - smoothstep(26., 42., r));
                let ground = normalize(vec3f(-hill.y, 1., -hill.z));
                n = normalize(mix(n, ground, .95 * bank));
            }
        }
        rough = .84;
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
        let nStrength = select(.42, .62, matId == MAT_BARK || matId == MAT_MASONRY) * (.35 + .65 * near);
        let tn = (dTex.xy * 2. - 1.) * nStrength;
        n = normalize(n + tanX * tn.x + tanY * tn.y);
        if matId == MAT_METAL {
            metallic = max(metallic, .78);
        } else if matId == MAT_ICE {
            metallic = 0.;
            // Deep channels reflect the sky. Thin, frosted edges scatter it.
            let milk = smoothstep(.22, .68, t.color.r);
            rough = clamp(dTex.z + .36 * milk, .12, .68);
            // Parallax internal glacial crack depth + Beer-Lambert cyan absorption.
            let pOff = vec2f(dot(v, tanX), dot(v, tanY)) * .12;
            let deepCrack = textureSampleGrad(pbrDetail, pbrSampler, pbrCoord + pOff, layer, pbrGradX, pbrGradY).z;
            // Old snow lies in the ice in beds, white with air or clear and blue. They show
            // from afar, where the texture is too fine to see.
            let bed = field(vec2f(w.y * .55 + 1.6 * field(w.xz * .06).x, dot(w.xz, vec2f(.05, .04)))).x;
            let clear = (1. - milk) * smoothstep(.25, .6, bed + .12 * (deepCrack - .5));
            pigment = mix(mix(pigment, vec3f(.82, .90, .94), .56 * milk), pigment * vec3f(.62, .80, .92), clear);
            // Light comes through the edges and the top, and little through a wall in shade.
            iceGlow = vec3f(.035, .14, .20) * (1. - milk) * baseAo * (.25 + .45 * clear) * (.3 + .7 * saturate(n.y + .45)) * (1. + .35 * deepCrack);
        }
    }

    // Ground-contact snow collar and soft base occlusion where standing props meet the slope.
    if t.surface.w == 0. && !isWindow && matId != MAT_CABIN_GLASS && matId != MAT_FOLIAGE && t.uv.y > .25 && t.surface.z < .85 && !(matId == MAT_STONE && t.props.y < 0.) {
        let driftNoise = field(w.xz * 1.7).x - .5;
        let footH = t.uv.x + driftNoise * .14;
        // Cabins and chairs hang metres below the point that carries them.
        let stands = smoothstep(-1.1, -.7, footH);
        baseAo *= mix(1., mix(.76, 1., smoothstep(-.05, .55, footH)), stands);
        if matId != MAT_ICE && metallic < .3 {
            collar = stands * (1. - smoothstep(-.04, .28, footH)) * .55 * (1. - smoothstep(60., 160., dist));
        }
    }

    let stuck = saturate(max(max(collar, cardSnow), t.surface.z * (.42 + n.y + .4 * noise(w.xz * 22.))));
    // Floodlights are off by day.
    var emission = select(t.surface.w, 4. * frame.head.w, t.surface.w == 4.);
    // Lanterns glow as they light the snow, by night and in a storm. On a
    // clear day a far one would be a few bright pixels that flicker.
    if t.surface.w == 6.75 || t.surface.w == 2.25 {
        emission *= max(frame.head.w, frame.sun.w);
    }
    // Spare resolved alpha carries background coverage through MSAA.
    return vec4f(lit(Surface(t.p, n, pigment, rough, metallic, baseAo, stuck, emission, foliageTrans, iceGlow, windowCol, isWindow), bank), t.covers);
}

// Only what `mask` has left in the depth comes here, so nothing has to be cut out again.
@fragment fn painted(t: Object, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    // Seen from underneath, the loaded lip is shaded snow. As the
    // branch sheds, the same cutout shows the needles beneath it.
    var face = t;
    if !front && u32(t.props.z + .5) == MAT_SNOW && t.props.y > 3.5 {
        let lip = smoothstep(.65, .95, face.surface.z) * (1. - smoothstep(13., 28., length(t.p)));
        face.color = mix(vec3f(.012, .074, .056), vec3f(.44, .59, .72), lip);
        face.n = mix(vec3f(0., -1., 0.), -t.n, lip);
        face.surface.z = 0.;
        face.props.x *= .68;
    }
    return paint(face);
}

struct Paint {
    @location(0) color: vec4f,
    @builtin(sample_mask) samples: u32,
}
// Nothing has cut this out before.
@fragment fn paintedOnce(t: Once) -> Paint {
    let dx = dpdx(t.pbrUv);
    let dy = dpdy(t.pbrUv);
    let color = paint(Object(t.pos, t.p, t.n, t.color, t.surface, t.uv, t.pbrUv, t.props, t.covers));
    let mat = u32(t.props.z + .5);
    let cut = mat == MAT_FOLIAGE || (mat == MAT_SNOW && t.props.y > 3.5);
    var samples = coverage(t.fade, .5);
    if cut {
        samples = treeCoverage(t.fade, t.pos.xy) & needles(round(t.props.y), t.pbrUv, dx, dy);
    }
    return Paint(color, samples);
}

@fragment fn paintedFar(t: Far) -> @location(0) vec4f {
    let seen = farTree(t, 0.);
    let share = 1. / max(seen.w, .01);
    let more = farTree(t, .5) * share;
    let local = more.xyz * 2. - 1.;
    let xz = mat2x2f(t.turn.xy, vec2f(-t.turn.y, t.turn.x)) * local.xz;
    let n = normalize(vec3f(xz.x, local.y, xz.y));
    let color = seen.rgb * share * seen.rgb * share;
    let snow = max(more.w * (1. - t.turn.z), windCoat(t.wind, t.turn.z) * (.62 + .38 * more.w));
    let open = clamp(length(local), .45, 1.02);
    let through = .38 * (1. - snow * .85);
    return vec4f(lit(Surface(t.p, n, color, .78, 0., open, snow, 0., through, vec3f(0.), vec3f(0.), false), 0.), 1.);
}
