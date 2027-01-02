// Draws thrown snow: a soft body of many small puffs with a sunny and a shaded
// side, drawn far to near, and in and around it solid grains and a few clods.
struct Puff {
    p: vec4f,
    info: vec4f,
    v: vec4f,
    light: vec4f,
}

struct Flake {
    p: vec4f,
    info: vec4f,
    v: vec4f,
}

struct Grid {
    corner: vec4f,
    lean: vec4f,
    cells: array<u32>,
}

const CLOD = 2.;
const SNOWFALL = 5.;
// Width of the crumb texture on the snow, m.
const TILE = .62;

@group(0) @binding(1) var terrain: texture_2d_array<f32>;
// What skiers dug and piled up, in 5 cm and 20 cm cells. See trails.rs.
@group(0) @binding(3) var pressed: texture_2d<f32>;
@group(0) @binding(8) var pressed_far: texture_2d<f32>;
// The layouts of spawn.wgsl.
@group(2) @binding(0) var<storage, read> puffs: array<Puff>;
@group(2) @binding(1) var<storage, read> flakes: array<Flake>;
@group(2) @binding(2) var<storage, read> order: array<u32>;
@group(2) @binding(3) var<storage, read> grid: Grid;
@group(2) @binding(4) var crumbs: texture_2d<f32>;
@group(2) @binding(5) var wrap: sampler;
@group(3) @binding(0) var zbuf: texture_depth_multisampled_2d;

const QUAD = array<vec2f, 4>(vec2f(-1, -1), vec2f(1, -1), vec2f(-1, 1), vec2f(1, 1));

// Height change by skiers at a point of the hill, as fine as ring `l` shows it.
fn dug(p: vec2f, l: i32) -> f32 {
    if l < 2 {
        let side = .05 * f32(textureDimensions(pressed).x);
        return textureSampleLevel(pressed, bilinear, p / side, 0.).x;
    }
    if l > 3 {return 0.;}
    let side = .2 * f32(textureDimensions(pressed_far).x);
    return textureSampleLevel(pressed_far, bilinear, p / side, 0.).x;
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

// Sun past trees, rocks, slopes and clouds. Uses mid (64 m) and far (240 m) cascades
// so spray plumes stay shadowed cleanly without self-shadowing in cascade 0.
fn openSun(p: vec3f) -> f32 {
    let veil = veiled();
    if veil == 1. {
        return 1.;
    }
    let open = clearOfSlope(p) * terrainLight(p);
    let step = 1.2 / vec2f(textureDimensions(shadows));
    for (var c = 1; c < 3; c++) {
        let q = frame.lights[c] * vec4f(p, 1.);
        if max(abs(q.x), abs(q.y)) > .98 || q.z <= 0. || q.z >= 1. {
            continue;
        }
        let uv = q.xy * vec2f(.5, -.5) + .5;
        let bias = select(.0009, .0014, c == 2);
        var light = 0.;
        for (var k = 0; k < 4; k++) {
            let at = uv + step * vec2f(f32(k & 1) - .5, f32(k>>1) - .5) * 1.6;
            light += .25 * textureSampleCompareLevel(shadows, comparison, at, c, q.z + bias);
        }
        return mix(open * light, 1., veil);
    }
    return mix(open, 1., veil);
}

fn hidden() -> vec4f {
    return vec4f(-3., -3., 0., 1.);
}

// How thick the spray is at a point, as optical depth for each metre.
fn thick(p: vec3f) -> f32 {
    var q = p - grid.corner.xyz;
    q.y -= dot(grid.lean.xy, q.xz);
    let at = vec3i(floor(q / grid.corner.w));
    let side = vec3i(64, 32, 64);
    if any(at < vec3i(0)) || any(at >= side) {
        return 0.;
    }
    return f32(grid.cells[at.x + side.x * (at.y + side.y * at.z)]) / 256.;
}

struct Soft {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) tile: vec2f,
    @location(2) p: vec3f,
    // Height above the snow.
    @location(3) over: f32,
    @location(4) @interpolate(flat) right: vec3f,
    @location(5) @interpolate(flat) up: vec3f,
    // Optical depth, random number, age, wetness.
    @location(6) @interpolate(flat) how: vec4f,
    @location(7) @interpolate(flat) light: vec4f,
    @location(8) @interpolate(flat) sky: f32,
    // Place in the texture for the finest grain, which nothing stretches.
    @location(9) grain: vec2f,
    // Puff world radius for soft-particle intersection fading.
    @location(10) @interpolate(flat) radius: f32,
}

// Motion along the ray to this particle does not move it across the
// picture. Removing motion along the camera axis instead turns a trail
// coming towards the lens into a set of bars across the skis.
fn apparent(p: vec3f, v: vec3f) -> vec3f {
    let forward = vec3f(frame.vp[0].w, frame.vp[1].w, frame.vp[2].w);
    // Bound the extension at the near plane and out of shot.
    let z = max(dot(p, forward), max(.4, .4 * length(p)));
    return v - p * (dot(v, forward) / z);
}

fn body(i: u32, f: Puff, right: vec3f, up: vec3f, shadow: bool) -> Soft {
    let r = f.p.w;
    var p = f.p.xyz;
    // A puff that comes down spreads on the snow and is gone with it.
    let under = ground(p.xz) + .25 * r - p.y;
    p.y += max(under, 0.);
    var out: Soft;
    out.pos = hidden();
    out.how = f.info;
    out.how.x *= 1. - smoothstep(0., .35, under);
    if out.how.x < .01 {
        return out;
    }
    // Drawn out along its finger, and a round patch where that points at the eye.
    let v = select(apparent(p, f.v.xyz), f.v.xyz, shadow);
    let flow = vec2f(dot(v, right), dot(v, up));
    let reach = length(flow);
    let turn = f.info.y * 6.283;
    let dir = normalize(mix(vec2f(cos(turn), sin(turn)), flow / max(reach, .0001), smoothstep(.1, .5, reach / r)));
    let long = 1. + reach / r;
    let axis = dir.x * right + dir.y * up;
    let side = dir.x * up - dir.y * right;
    let q = QUAD[i];
    let corner = p + (q.x * long * axis + q.y * side) * r;
    out.pos = onScreen(corner);
    out.uv = q;
    // Fine threads along the finger, as long as it is and of one width on every puff.
    out.tile = q * vec2f(.3 * long, 1.) * r / TILE + vec2f(f.info.y * 17.3, f.info.y * 41.7 + f.info.z * .32);
    // Finer near the camera, where it would turn into flakes.
    let near = clamp(length(p) / 3.6, .3, 1.);
    out.grain = q * vec2f(.55 * long, 1.) * r / (.55 * TILE * near) + vec2f(f.info.y * 31.7, f.info.y * 11.3 + f.info.z * .61);
    out.p = corner;
    out.over = corner.y - ground(corner.xz);
    out.right = axis;
    out.up = side;
    out.light = f.light;
    out.sky = f.v.w;
    out.radius = r;
    return out;
}

fn nothing() -> Soft {
    var out: Soft;
    out.pos = hidden();
    return out;
}

@vertex fn puff(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> Soft {
    let f = puffs[order[instance]];
    if f.light.w < 0. {
        return nothing();
    }
    var out = body(i, f, normalize(frame.inverse[0].xyz), normalize(frame.inverse[1].xyz), false);
    if out.how.x >= .01 {
        out.light.w *= openSun(f.p.xyz);
    }
    return out;
}

// The same puffs seen from the sun.
@vertex fn puff_shadow(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> Soft {
    // Sample half the puffs. Doubling the optical depth made even the
    // last thin wisps leave scattered, fully opaque shadow texels.
    var f = puffs[instance];
    if fract(f.info.y * 37.3) < .5 {
        return nothing();
    }
    // Not cut off where the near map ends.
    let q = frame.lights[0] * vec4f(f.p.xyz, 1.);
    // The ski trail already shades the snow that has settled onto it.
    let loft = smoothstep(0., .5, f.p.y - ground(f.p.xz));
    f.info.x *= (1. - smoothstep(.7, .97, max(abs(q.x), abs(q.y)))) * loft;
    let x = normalize(cross(frame.sun.xyz, vec3f(0., 1., 0.)));
    return body(i, f, x, cross(x, frame.sun.xyz), true);
}

// Optical depth of a puff at a point of it. `thread` is how much snow flies along this line of
// the finger. There is no outline: it only gets thinner, sooner between the threads.
fn depth(t: Soft, thread: f32) -> f32 {
    let inside = max(0., 1. - dot(t.uv, t.uv));
    let touch = smoothstep(-.03, .09, t.over);
    let strands = mix(.28, 1.8, smoothstep(.12, .86, thread));
    return t.how.x * 3.15 * inside * inside * mix(1., strands, .65 + .18 * t.how.y) * touch;
}

@fragment fn mask(t: Soft) {
    let thread = textureSample(crumbs, wrap, t.tile).x;
    // Snow in the air lets part of the light through, a thin veil nearly all.
    if smoothstep(.28, .9, 1. - exp(-.9 * depth(t, thread))) < .02 + .98 * hash(floor(t.pos.xy) + t.how.y * 97.) {
        discard;
    }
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

// Thrown snow is lit like the slope it came from: by the same sky in the shade, where it all but
// melts into the slope, and by the sun where that shines on it. `thin` is 1 for a veil that light
// gets through and 0 for packed snow, `least` the sunlight on the side that faces away.
fn snowLight(n: vec3f, lit: f32, wet: f32, thin: f32, least: f32) -> vec3f {
    let slope = normalize(vec3f(-grid.lean.x, 1., -grid.lean.y));
    let m = normalize(slope + .6 * n);
    // A thin veil gathers skylight from both sides. Its extra backlight
    // disappears in the shade along with direct light on the snowbed.
    let veil = thin * mix(.14, .25, lit);
    let sky = frame.ambient.rgb * skyOn(m) * (1. + .13 * lit + veil)
        + vec3f(.072, .071, .063) * (1. - lit) * (.58 + .42 * m.y) * sunshine();
    // On its way through, warm light turns white.
    let white = mix(frame.direct.rgb, vec3f(dot(frame.direct.rgb, vec3f(.3, .5, .2))), .20);
    let key = white * lit * mix(least, 1., smoothstep(-.4, .8, dot(n, frame.sun.xyz)));
    return (sky + key) * (vec3f(.91, .972, 1.) - wet * vec3f(.19, .18, .14));
}

// Sunlight on the side of thrown snow that faces away from the sun, more when one looks toward it.
fn behind(p: vec3f) -> f32 {
    return mix(.5, .95, smoothstep(-.6, .5, dot(normalize(p), frame.sun.xyz)));
}

// Fine snow sends most of the light on the way it came, so against the sun a veil lights up.
fn through(p: vec3f, lit: f32) -> vec3f {
    let ahead = saturate(dot(normalize(p), frame.sun.xyz));
    return frame.direct.rgb * lit * (.09 * ahead + .65 * pow(ahead, 6.) + .74 * pow(ahead, 36.));
}

// Average coverage after the depth test so a subpixel ski, branch or snow
// lip only hides the part of a plume it actually covers.
fn visibility(pos: vec4f, range: f32) -> f32 {
    let tc = clamp(vec2i(pos.xy), vec2i(0), vec2i(textureDimensions(zbuf)) - 1);
    let near = .06 / max(pos.z, 1e-5);
    var visible = 0.;
    for (var s = 0; s < 4; s++) {
        let groundDepth = .06 / max(textureLoad(zbuf, tc, s), 1e-5);
        visible += .25 * smoothstep(0., range, groundDepth - near);
    }
    return visible;
}

@fragment fn puff_paint(t: Soft) -> @location(0) vec4f {
    let tex = textureSample(crumbs, wrap, t.tile);
    // Keep soft cohesive snow texture even in thin veils without harsh static speckling.
    let fine = smoothstep(.15, .85, textureSample(crumbs, wrap, t.grain).y);
    var share = 1. - exp(-depth(t, tex.x) * (.48 + .92 * fine));
    if share < .004 {
        discard;
    }
    share *= visibility(t.pos, max(.09, t.radius * .45));
    if share < .004 {
        discard;
    }
    let toward = normalize(cross(t.right, t.up));
    let facing = select(-toward, toward, dot(toward, t.p) < 0.);
    let own = t.up * (t.uv.y * .6 + (tex.w - .5) * .7) + facing * .5;
    let n = normalize(own * .35 + t.light.xyz * 1.25 + vec3f(0., .15, 0.));
    // The last sun of the day shines through the length of it. Dark against a bright slope it
    // would be smoke.
    let low = 1. - smoothstep(.13, .24, frame.sun.y);
    let sun = mix(t.light.w, sqrt(t.light.w), .7 * low);
    // The packed heel of a plume is in its own shade. Its fine upper
    // edge catches the light even as it thins and leaves the slope.
    let lift = smoothstep(.015, .30, t.over);
    let thin = (1. - share) * (.4 + .6 * lift) * t.sky;
    let back = behind(t.p);
    let color = snowLight(n, sun, t.how.w, thin, back + .15 * low)
        * mix(.56, 1., t.sky) * mix(vec3f(.63, .73, .86), vec3f(1.), lift)
        + through(t.p, sun) * (.22 + .78 * thin) * (1. - .5 * t.how.w)
        + warmLamps(t.p,n,.12)*(.56+.26*thin);
    return vec4f(air(t.p, color) * share, share);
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

struct Speck {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) color: vec3f,
    // Coverage, seed, then 1 for a clod, 0 for spray, or the negative
    // screen radius in pixels for falling snow.
    @location(2) @interpolate(flat) how: vec3f,
}

@vertex fn grain(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> Speck {
    let f = flakes[instance];
    let kind = floor(f.info.y);
    let clod = kind == CLOD;
    let wet = fract(f.info.y) * 2.;
    var p = f.p.xyz;
    var r = f.p.w;
    var cover = f.info.x;
    var v = f.v.xyz;
    let random = f.info.z;
    var spinTime = f.info.w;
    if kind < SNOWFALL {
        let rest = ground(p.xz) + max(.004, .4 * r);
        let under = rest - p.y;
        if under > 0. {
            p.y = rest;
            // Lose the streak as the grain beds in. Keep the face a
            // tumbling clod landed on instead of snapping back to rest.
            spinTime -= min(spinTime, under / max(.6, -v.y));
            v *= 1. - smoothstep(0., .08, under);
            cover *= 1. - smoothstep(.02, .30, under);
            r *= 1. - select(0., smoothstep(.05, .45, under), clod);
        }
    }
    if cover < .03 {
        return Speck(hidden(), vec2f(0.), vec3f(0.), vec3f(0.));
    }
    let right = normalize(frame.inverse[0].xyz);
    let up = normalize(frame.inverse[1].xyz);
    let clip = straight(p);
    // Grains thinner than a pixel keep a pixel's width and cover less of it.
    let pixel = max(0., clip.w) * length(frame.inverse[1].xyz) * frame.viewport.w;
    let least = pixel * .95;
    if r < least {
        cover *= max(select(.28, 0., kind < SNOWFALL), r / least);
        r = least;
    }
    let motion = select(apparent(p, v), v, kind == SNOWFALL);
    let flow = vec2f(dot(motion, right), dot(motion, up));
    let speed = length(flow);
    var dir = flow / max(speed, .001);
    if clod || speed < .2 {
        let turn = random * 6.283 + spinTime * (14. * random - 7.);
        dir = vec2f(cos(turn), sin(turn));
    }
    // A thrown grain leaves a short glint. Spread its coverage along
    // the exposure instead of stretching a solid white line across the ski.
    var trail = 0.;
    // No streak on a held frame, after a camera cut, or with blur off.
    let exposed = frame.groom.w > 0.;
    if kind == SNOWFALL && exposed {
        // The nearest flakes streak past the camera. Keep the direction
        // set by relative motion, including a calm, vertical fall at rest.
        trail = min(speed * mix(.00115, .0032, f.info.w), 1.6 * r);
        cover *= r / (r + .55 * trail);
    } else if kind != SNOWFALL && !clod && exposed {
        trail = min(speed * .0008, f.p.w * (.55 + 1.1 * random));
        cover *= r / (r + trail);
    }
    let q = QUAD[i];
    let corner = p + (dir.x * right + dir.y * up) * q.x * (r + trail) + (dir.x * up - dir.y * right) * q.y * r;
    // The body of the spray shades the grains in and behind it.
    let sun = frame.sun.xyz;
    let over = .25 * (thick(p + sun * .15) + thick(p + sun * .4)) + .4 * thick(p + sun * .8);
    let lit = openSun(p) * max(exp(-.35 * over), .8 * exp(-.04 * over));
    // Each grain shows the sun one of its faces.
    let face = normalize(vec3f(random - .5, .1 + .7 * fract(random * 7.13), fract(random * 31.7) - .5));
    var color = snowLight(face, lit, wet, .5, behind(p)) + through(p, lit) + warmLamps(p,face,.22);
    // Now and then a face flashes.
    let spin = fract(random * 53.7 + frame.eye.w * (2.5 + 5. * fract(random * 13.3)));
    let flash = .35 * (1. - smoothstep(0., .1, abs(spin - .5))) * min(1., 3. * pixel / r);
    color += vec3f(1., .96, .84) * lit * f.v.w * 5. * flash * frame.direct.w / 16.;
    var uv = q;
    var shape = f32(clod);
    if kind == SNOWFALL {
        // The crystal tumbles in its own time, independent of refresh rate.
        // Foreshorten one axis as the plate rolls away from the eye.
        let phase = 6.283185 * random + frame.eye.w * (1.7 * fract(random * 23.7) - .85);
        let axis = vec2f(cos(phase), sin(phase));
        let tilt = sin(phase * 2.3 + 17. * random);
        uv = vec2f(dot(q, axis), dot(q, vec2f(-axis.y,axis.x)));
        uv.y *= 1. + .96 * tilt * tilt;
        // Very near clumps pass out of focus. Lose the fine branches
        // before they turn into large sharp stars across the view.
        let detail = mix(1., 4., smoothstep(2., 5., length(p)));
        // The tumbling near faces catch the diffuse sky in a squall.
        color *= 1. + f.info.w * (.12 + .32 * fract(random * 27.1));
        shape = -min(detail, .5 * r / max(pixel, .00001));
    }
    return Speck(onScreen(corner), uv, air(p, color), vec3f(cover, random, shape));
}

// Fold to the closest of six growth directions. At a distance a crystal
// covers a fraction of a pixel. Resolve its facets and branches only when
// they span enough samples. The centre varies from a plate to an open dendrite.
fn crystal(uv: vec2f, seed: f32, pixels: f32) -> f32 {
    let p = abs(uv);
    let diag = dot(p, vec2f(.5, .8660254));
    let x = max(p.x, diag);
    let y = select(p.y, abs(.8660254 * p.x - .5 * p.y), diag > p.x);
    let edge = max(.014, .47 / max(1., pixels));
    if pixels < 1.5 {
        return 1. - smoothstep(.20, 1., x);
    }
    let plate = .19 + .38 * fract(seed * 19.9);
    let spine = .045 + .044 * fract(seed * 7.3);
    let core = x - plate;
    let ray = max(y - spine * (1.25 - .55 * x), x - .96);
    // Two finer ribs grow at sixty degrees from each stem.
    let fork = x - .57735 * y;
    let first = abs(fork - (.35 + seed * .09));
    let second = abs(fork - (.62 + seed * .06));
    let ribs = min(max(first - .76 * spine, y - .25),
                   max(second - .64 * spine, y - .17));
    let branches = min(core, min(ray, ribs));
    let d = mix(x - .64, branches, smoothstep(1.5, 6.5, pixels));
    return 1. - smoothstep(-edge, edge, d);
}

// `how` is the same in all pixels of a grain, so all of them ask for `fwidth` or none. A
// browser cannot see that and would refuse it. In front of the question it would cost the
// five cuts of a chip for every flake.
@diagnostic(off, derivative_uniformity)
@fragment fn grain_paint(t: Speck) -> Paint {
    var inside = 1. - smoothstep(.55, 1.05, dot(t.uv, t.uv));
    var color = t.color;
    if t.how.z < 0. {
        inside = crystal(t.uv, t.how.y, -t.how.z);
    } else if t.how.z > .5 {
        let cut = chip(t.uv, t.how.y);
        inside = saturate(cut.x / max(fwidth(cut.x), .02) + .5);
        color *= .86 + .18 * dot(cut.yz, vec2f(.4, .9)) * step(cut.x, .5);
    }
    // Gentle dither keeps faint grains smooth without noisy stipple halos.
    let share = t.how.x + (hash(floor(t.pos.xy) + t.how.y * 311.) - .5) * .10;
    let samples = covered(share * inside, t.how.y);
    if samples == 0u {
        discard;
    }
    return Paint(vec4f(color, 0.), samples);
}

// Each source feeds a short train of overlapping wisps. A train travels
// through the gust field. Its phase never depends on the instantaneous gust.
@group(2) @binding(6) var<storage,read> sources: array<vec4f>;

// Two vec4s per bank, after the falling loads (sluff::ROLLS).
const ROLLS = 6u;
fn slideBase() -> u32 {
    return arrayLength(&sources) - 2u*ROLLS;
}

struct Drift {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) tile: vec3f, // xy for the snow texture, xz for wind eddies
    @location(2) tint: vec4f,
    @location(3) @interpolate(flat) fade: f32,
}

fn noDrift() -> Drift {
    return Drift(hidden(), vec2f(0.), vec3f(0.), vec4f(0.), 1.);
}

// A small jump in grade can move the end of a long strand by metres.
// Interpolate both height and grade, wrapping each corner of the ring.
fn driftSample(texel: vec2f, l: i32) -> vec3f {
    let cell = vec2i(floor(texel));
    let f = fract(texel);
    let a = textureLoad(terrain, cell & vec2i(127), l, 0).xyz;
    let b = textureLoad(terrain, (cell + vec2i(1, 0)) & vec2i(127), l, 0).xyz;
    let c = textureLoad(terrain, (cell + vec2i(0, 1)) & vec2i(127), l, 0).xyz;
    let d = textureLoad(terrain, (cell + vec2i(1)) & vec2i(127), l, 0).xyz;
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y) + vec3f(frame.levels[l].w, 0., 0.);
}

// Clip rings are centred ahead of the eye. Blend into the next coarser
// ring before this one scrolls away. Its cells are twice as wide.
fn driftBed(p: vec2f) -> vec3f {
    let world = frame.eye.xz + p - .025;
    for (var l = 0; l < 9; l++) {
        let level = frame.levels[l];
        if level.z <= 0. {continue;}
        let texel = world / level.z;
        let delta = abs(texel - level.xy);
        let edge = max(delta.x, delta.y);
        if edge < 54. {
            let fine = driftSample(texel, l);
            if edge <= 40. {return fine;}
            return mix(fine, driftSample(.5 * texel, l + 1), smoothstep(40., 54., edge));
        }
    }
    return driftSample(world / frame.levels[9].z, 9);
}

fn slopeSample(p: vec2f, l: i32) -> vec3f {
    let level = frame.levels[l];
    let texel = (frame.eye.xz + p - .025) / level.z;
    let cell = round(texel);
    let base = textureLoad(terrain, vec2i(cell) & vec2i(127), l, 0);
    return vec3f(base.x + level.w + dot(base.yz, (texel-cell)*level.z),base.yz);
}

// Broad world-space wind fetch lanes: 0 in the quiet snow gaps between streams
// and up to 1 along active channels. Far sheets read the broad fetch alone so
// individual segments of a long sheet never snap off mid-ribbon.
fn driftLane(world_xz: vec2f, along: vec2f, tier: f32) -> f32 {
    let across = vec2f(-along.y, along.x);
    let u = dot(world_xz, along);
    let v = dot(world_xz, across) + 3.4 * sin(u * .026 + 1.2 * sin(dot(world_xz, across) * .031));
    let broad = field(vec2f(v * .055, u * .011) + 17.3);
    let narrow = field(vec2f(v * .14 + broad.y * 1.1, u * .024) + 41.7);
    let fineShare = 1. - smoothstep(.3, 1.7, tier);
    let mix_lane = mix(broad.x, .64 * broad.x + .36 * narrow.x, fineShare);
    return smoothstep(.37, .63, mix_lane);
}

// Smooth partition-of-unity horizontal distance weight across the three
// world-locked scales: near snakes (tier 0) grow out of mid slope veils
// (tier 1), which grow out of far ridge/slope sheets (tier 2) with no ring edge.
fn driftScaleWeight(dist: f32, tier: f32) -> f32 {
    let medium = frame.effects.w > .5;
    let t01 = select(vec2f(18., 34.), vec2f(15., 28.), medium);
    let t12 = select(vec2f(64., 98.), vec2f(52., 80.), medium);
    let farEnd = select(vec2f(160., 242.), vec2f(120., 188.), medium);
    if tier < .5 {
        return smoothstep(1.8, 5.2, dist) * (1. - smoothstep(t01.x, t01.y, dist));
    }
    if tier < 1.5 {
        return smoothstep(t01.x, t01.y, dist) * (1. - smoothstep(t12.x, t12.y, dist));
    }
    return smoothstep(t12.x, t12.y, dist) * (1. - smoothstep(farEnd.x, farEnd.y, dist));
}

struct Spindrift {
    @builtin(position) pos: vec4f,
    @location(0) @interpolate(flat) along: vec3f,
    @location(1) @interpolate(flat) across: vec3f,
    @location(2) @interpolate(flat) up: vec3f,
    @location(3) @interpolate(flat) origin: vec3f,
    @location(4) @interpolate(flat) flow: vec4f,
    @location(5) @interpolate(flat) core: vec3f,
    @location(6) @interpolate(flat) rim: vec3f,
    @location(7) @interpolate(flat) sun: vec3f,
    @location(8) @interpolate(flat) sampling: vec3f, // crosswind radius, texture LOD, distance tier
}

fn noSpindrift() -> Spindrift {
    var out: Spindrift;
    out.pos = hidden();
    return out;
}

// Extremes of (centre + dot(axis, q)) / (w + dot(depth, q)) over the unit ball q.
fn driftExtent(centre: f32, w: f32, axis: vec3f, depth: vec3f, reach: f32) -> vec2f {
    let sides = vec2f(-1., 1.);
    if w <= reach + .06 {
        let edge = centre + sides * length(axis);
        return edge / select(vec2f(.06), vec2f(w + reach), edge * sides < vec2f(0.));
    }
    let ndc = centre / w;
    let offset = axis - ndc * depth;
    let a = (w - reach) * (w + reach);
    let b = -dot(offset, depth);
    let spread = sqrt(b * b + a * dot(offset, offset));
    return vec2f(ndc) + (b + sides * spread) / a;
}

// Bound the complete volume in screen space. The quad itself carries no density.
fn driftQuad(i: u32, p: vec3f, shape: mat3x3f) -> vec4f {
    let clip = straight(p);
    let projection = transpose(frame.vp);
    let depth = projection[3].xyz * shape;
    let reach = length(depth);
    if clip.w + reach <= .06 {
        return hidden();
    }
    let x = driftExtent(clip.x, clip.w, projection[0].xyz * shape, depth, reach);
    let y = driftExtent(clip.y, clip.w, projection[1].xyz * shape, depth, reach);
    var lo = vec2f(x.x, y.x);
    var hi = vec2f(x.y, y.y);
    if frame.lens.x > 0. {
        let near = clamp(vec2f(0.), lo, hi) * frame.lens.yz;
        let far = max(abs(lo), abs(hi)) * frame.lens.yz;
        let rays = sqrt(1. + vec2f(dot(near, near), dot(far, far)));
        let scale = max(vec2f(frame.lens.w), (1. + frame.lens.x) / (1. + frame.lens.x * rays));
        lo = min(lo * scale.x, lo * scale.y);
        hi = max(hi * scale.x, hi * scale.y);
    }
    if any(lo >= vec2f(1.)) || any(hi <= vec2f(-1.)) {
        return hidden();
    }
    let ndc = mix(max(lo, vec2f(-1.)), min(hi, vec2f(1.)), .5 + .5 * QUAD[i]);
    return vec4f(ndc, 0., 1.);
}

const DRIFT_SAMPLES = 8u; // DRIFT_QUADS in particles.rs
const DRIFT_MIN_MASS = .002;
const DRIFT_MAX_PATH = 1.42;

@vertex fn drift(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32) -> Spindrift {
    let slot = 1u + 3u * (id / DRIFT_SAMPLES);
    let source = sources[slot];
    let site = sources[slot + 1u];
    let rock = sources[slot + 2u];
    let tier = rock.w;
    let mean = frame.look.yz;
    let speed = length(mean);
    let along = mean / max(.01, speed);
    let across = vec2f(-along.y, along.x);
    let seed = site.y;
    let crest = max(0., site.x);
    let hollow = max(0., -site.x);

    // Near-ground saltation runs at roughly half the 10 m wind speed, with long
    // lifetimes so connected snakes glide across the slope without flickering.
    let lifeScale = select(select(1., 1.75, tier > .5), 2.85, tier > 1.5);
    let life = (2.55 + .85 * seed) * lifeScale;
    let age = fract(frame.eye.w / life + site.y * 17.3);
    let pace = min(14.5, speed * (.47 + .16 * seed));
    let reach = life * pace;

    // Local ground-hugging wind direction at this world-locked source: cross-slopes
    // deflect surface drift gently downhill, shared smoothly by neighbouring sources.
    let srcBed = driftBed(source.xy);
    let crossGrade = clamp(dot(srcBed.yz, across), -.6, .6);
    let localAlong = normalize(along - across * (crossGrade * .15));
    let localAcross = vec2f(-localAlong.y, localAlong.x);

    let middle = source.xy + localAlong * (age * reach);
    let midHoriz = length(middle);
    let maxHoriz = select(select(46., 124., tier > .5), 275., tier > 1.5);
    let clip = straight(vec3f(middle.x, site.z, middle.y));
    if site.w <= 0. || clip.w < -36. || midHoriz > maxHoriz {
        return noSpindrift();
    }

    // Whole-strand checks sample middle and both ends so a long sheet never pops
    // when a travelling gust front first reaches its upwind or downwind tip.
    let onset = max(min(source.z, 9.2), speed * .81);
    let spanMax = select(select(9.0, 21., tier > .5), 38., tier > 1.5);
    let endA = middle - localAlong * (spanMax * .5);
    let endB = middle + localAlong * (spanMax * .5);
    let midGust = max(gust(middle), max(gust(endA), gust(endB)));
    let midBoost = 1. + .30 * crest + select(0., .24, rock.z > 0.) - .16 * hollow;
    let scaleNear = driftScaleWeight(max(1.9, midHoriz - spanMax), tier);
    let scaleFar = driftScaleWeight(midHoriz + spanMax, tier);
    let scaleMid = driftScaleWeight(midHoriz, tier);
    if max(scaleMid, max(scaleNear, scaleFar)) <= .001
        || speed * midGust * midBoost < onset - .8
    {
        return noSpindrift();
    }

    let u = (f32(id % DRIFT_SAMPLES) + .5) / f32(DRIFT_SAMPLES);
    let spanBase = select(select(10.5 + seed * 5.5, 25. + seed * 12., tier > .5), 48. + seed * 22., tier > 1.5);
    let span = min(reach * .86, spanBase);
    let distance = age * reach + (u - .5) * span;
    let meanderScale = select(select(1., 2.1, tier > .5), 3.8, tier > 1.5);
    // Snow starts in a narrow tongue and spreads as it travels.
    let width = select(select(.87 + .76 * seed, 2.8 + 1.7 * seed, tier > .5), 7.5 + 4.0 * seed, tier > 1.5);
    let roll = sin(15.7 * u - 10. * age + 19. * seed);
    let halfW = width * (.72 + .44 * (1. - u) + .11 * roll);

    // Use the prevailing direction for the phase of the whole field. A
    // small change in local grade must not shift it by hundreds of metres.
    let worldSource = frame.eye.xz + source.xy;
    let rawXZ = source.xy + localAlong * distance;
    let baseWorld = worldSource + localAlong * distance;
    let uWorld = dot(baseWorld, along);
    let vWorld = dot(baseWorld, across);
    let phaseBroad = uWorld * .052 + 1.7 * sin(vWorld * .043 + 1.1);
    let phaseMid = uWorld * .145 + 1.9 * cos(vWorld * .085 + 2.3);
    let midShare = 1. - .45 * smoothstep(.5, 1.8, tier);
    let wBroad = sin(phaseBroad) * 3.1;
    let wMid = sin(phaseMid) * .95 * midShare;
    let dBendDu = cos(phaseBroad) * (.052 * 3.1) + cos(phaseMid) * (.145 * .95 * midShare);
    let flowAlong = normalize(localAlong + localAcross * dBendDu);
    let flowAcross = vec2f(-flowAlong.y, flowAlong.x);
    let contourBend = -crossGrade * (.85 * meanderScale);
    let bend = wBroad + wMid + contourBend;
    let sideJitter = .22 * sin(site.y * 31.) * halfW;
    var xz = rawXZ + localAcross * (bend + sideJitter);

    // Boulder deflection and concentrated leeward wake tail on near snakes.
    var rockWake = 0.;
    if tier < .5 && rock.z > 0. {
        let rel = xz - rock.xy;
        let down = dot(rel, localAlong);
        let side = dot(source.xy - rock.xy, localAcross) + .25 * sin(seed * 31.);
        let width = rock.z + .26;
        let around = 1. - smoothstep(0., width * 2.2, abs(down));
        xz += localAcross * around * sign(side + .001) * max(0., width - abs(side));
        let behindRock = smoothstep(-.1, rock.z * .8, down) * (1. - smoothstep(rock.z * 1.6, rock.z * 7.5, down));
        let inWake = 1. - smoothstep(rock.z * .35, rock.z * 1.5, abs(dot(xz - rock.xy, localAcross)));
        rockWake = behindRock * inWake;
    }

    let bed = driftBed(xz);
    let dist = length(xz);
    let scaleW = driftScaleWeight(dist, tier);
    let local = gust(xz);

    let probe = select(select(3.6, 11.0, tier > .5), 22., tier > 1.5);
    let upBed = driftBed(xz - flowAlong * probe);
    let gradeHere = dot(bed.yz, flowAlong);
    let gradeUp = (bed.x - upBed.x) / probe;
    // Convex roll-overs and lips launch spindrift; concave hollows shelter snow.
    let lip = clamp((gradeUp - max(gradeHere, -.65)) * 1.6, 0., 1.);
    let pocket = clamp((gradeHere - gradeUp) * 2.2, 0., 1.);

    let shelter = site.w * (.14 + .86 * smoothstep(-.88, -.20, site.x - .35 * pocket));
    let effWind = speed * local * (1. + .30 * crest + .26 * lip + .28 * rockWake - .15 * hollow - .14 * pocket);
    let pulse = smoothstep(onset, onset + max(1.8, speed * .20), effWind);

    let laneSample = mix(frame.eye.xz + xz, frame.eye.xz + middle, smoothstep(.4, 1.6, tier));
    let lane = driftLane(laneSample, along, tier);
    let channel = mix(lane, 1., clamp(.55 * crest + .62 * lip + .76 * rockWake, 0., .88));

    let hard = smoothstep(8., 13., source.z);
    let supply = min(1., source.w * (1.25 + .70 * crest + 8.8 * hard) + .60 * hard * smoothstep(.04, .16, source.w));
    let tierGain = select(select(.84, .61, tier > .5), .45, tier > 1.5);
    var density = supply * shelter * pulse * channel * tierGain * scaleW * sources[0].w;
    // Exposed lips can stay above the lifting threshold through a lull.
    // Let the same travelling gusts load and thin a strand even there.
    let surge = smoothstep(.08, .36, local - frame.air.y);
    density *= mix(1., mix(.24, 1.60, surge), min(1., 2. * frame.air.x));
    density *= (1. + .46 * crest + .56 * lip + .72 * rockWake);
    density *= smoothstep(0., .22, age) * (1. - smoothstep(.68, 1., age));
    let envelope = 4. * u * (1. - u);
    density *= envelope * envelope * mix(.72, 1.2, u);
    if density < .006 {
        return noSpindrift();
    }

    let dPos = max(0., distance);

    // Blend toward a second launch point while the strand is still on
    // the snow there. Switching arcs on the moving tip's grade made it jump.
    let n0 = normalize(vec3f(-srcBed.y, 1., -srcBed.z));
    let g0 = clamp(dot(srcBed.yz, localAlong), -.54, -.03);
    let grav = select(.016, .028, tier < .5);
    var airY = srcBed.x + g0 * dPos - grav * dPos * dPos;
    var nLaunch = n0;
    let s1 = reach * .38;
    let approach = smoothstep(s1 * .30, s1, dPos);
    if approach > 0. {
        let midLaunchBed = driftBed(source.xy + localAlong * s1);
        let n1 = normalize(vec3f(-midLaunchBed.y, 1., -midLaunchBed.z));
        let drop01 = (srcBed.x + g0 * s1) - midLaunchBed.x;
        let p1Attached = (1. - smoothstep(1., 2.2, drop01)) * smoothstep(.68, .82, n1.y);
        let g1 = clamp(dot(midLaunchBed.yz, localAlong), -.54, -.03);
        let ds1 = dPos - s1;
        let airY1 = midLaunchBed.x + g1 * ds1 - grav * ds1 * max(0., ds1);
        let w1 = p1Attached * approach;
        airY = mix(airY, airY1, w1);
        nLaunch = normalize(mix(n0, n1, w1));
    }

    let airDrop = max(0., airY - bed.x);
    let leeBreak = max(smoothstep(.48, .78, -gradeHere), smoothstep(1.6, 3.4, airDrop));

    // The long arcs point downhill. Near the snow, carry the rising
    // flow over a convex lip until the upwind probe clears it too.
    let climb = min(dot(upBed.yz, flowAlong), .68);
    let rollOff = smoothstep(.12, .40, climb) * smoothstep(0., .16, climb - gradeHere);
    let carry = select(0., rollOff * smoothstep(3., 8., pace) * (1. - leeBreak), tier < .5);
    let freeAir = max(smoothstep(.32, 1.7, airDrop) * leeBreak, .32 * carry);
    var y = bed.x + max(airDrop * leeBreak, .43 * carry);

    // Fade at the foot of a wall and limit the climb even for invisible
    // corners. Otherwise a sheet stretches up the cliff as it fades.
    let rawNormal = normalize(vec3f(-bed.y, 1., -bed.z));
    let onWall = 1. - freeAir;
    let rockFace = 1. - smoothstep(.55, .76, rawNormal.y);
    let steepClimb = smoothstep(.82, 1.35, dot(bed.yz, flowAlong));
    let maxClimbY = srcBed.x + .68 * dPos + 1.8;
    let overClimb = max(0., y - maxClimbY);
    y = min(y, maxClimbY);
    let wallFade = (1. - onWall * rockFace)
        * (1. - onWall * steepClimb)
        * (1. - onWall * smoothstep(0., 2.2, overClimb));
    density *= wallFade;

    let airFade = (1. / (1. + airDrop * select(.26, .55, tier < .5)))
        * (1. - smoothstep(select(5.5, 2.2, tier < .5), select(14.5, 5.8, tier < .5), airDrop));
    density *= mix(1., airFade, freeAir);

    // Thin the plume as it spreads above the surface.
    let thickness = min(.86, 1.45 * density) * (1. - .45 * carry);
    if thickness <= .006 {
        return noSpindrift();
    }

    let lee = (.18 * lip * meanderScale + .24 * freeAir * select(1.4, .35, tier < .5))
        * (1. - smoothstep(.62, 1., age));

    let airNormal = normalize(mix(nLaunch, vec3f(0., 1., 0.), .42));
    let nSlope = normalize(mix(mix(rawNormal, nLaunch, onWall * rockFace), airNormal, freeAir));
    let slopeAcross = normalize(vec3f(flowAcross.x, dot(bed.yz, flowAcross) * (1. - freeAir), flowAcross.y));

    // The downwind shoulder rolls upward and sheds a lower, wider tail.
    // Lips and rock wakes can lift both off the bed.
    let eddy = field(baseWorld * .085 + 63.1).z;
    let billow = (.57 + .56 * u + .16 * roll) * (.77 + .46 * eddy) * (1. + .30 * freeAir);
    let baseH = select(select(.34 + .22 * seed, .86 + .52 * seed, tier > .5), 1.62 + .89 * seed, tier > 1.5);
    let lift = saturate(lip + .52 * rockWake + .24 * crest + freeAir);
    let halfH = baseH * (1. + 1.15 * lift) * billow + .42 * lee;
    let clearance = select(select(.03, .072, tier > .5), .16, tier > 1.5);

    let p = vec3f(xz.x, y, xz.y) + nSlope * (clearance + (.30 + .25 * u) * halfH + lee);
    let tangent = normalize(cross(nSlope, slopeAcross));
    let lateral = cross(tangent, nSlope);
    let basis = mat3x3f(tangent, lateral, nSlope);
    let pitch = span / f32(DRIFT_SAMPLES);
    let radii = vec3f(1.53 * pitch, halfW, halfH);
    // Even the longest ray through the outer shell is below the mass cutoff.
    let shell = sqrt(1. - sqrt(DRIFT_MIN_MASS / (DRIFT_MAX_PATH * thickness)));
    let quad = driftQuad(i, p, mat3x3f(tangent * radii.x * shell, lateral * halfW * shell, nSlope * halfH * shell));
    if quad.x < -1. {
        return noSpindrift();
    }

    let land = terrainMap4(p);
    let svf = skyPast(land);
    let lowSun = 1. - smoothstep(.13, .26, frame.sun.y);
    let rawLit = sunPast(p, land);
    let lit = mix(rawLit, sqrt(rawLit), .65 * lowSun);
    let sunFactor = clamp(sunshine(), 0., 1.);
    let skyBounce = 1.32 + .12 * lit;
    let skyDome = mix(skyOn(nSlope), skyOn(vec3f(0., 1., 0.)), .65);
    let sky = frame.ambient.rgb * svf * skyDome * skyBounce
        + vec3f(.072, .071, .063) * (1. - lit) * (.68 + .32 * nSlope.y) * sunFactor;
    let slopeSun = sunOn(dot(nSlope, frame.sun.xyz));
    let grainSun = max(slopeSun * 1.24, .42 + .52 * behind(p));
    let warmWhite = mix(frame.direct.rgb, vec3f(dot(frame.direct.rgb, vec3f(.3, .5, .2))), .20);
    let key = warmWhite * lit;
    let scatter = through(p, lit);
    let lamp = warmLamps(p, nSlope, .08);
    let core = air(p, sky * vec3f(.88, .94, 1.) + .66 * grainSun * key + .33 * scatter + .62 * lamp);
    let nearBed = tier < .5;
    let rim = air(p, select(1.24, 1.40, nearBed) * sky + max(grainSun, .91 + .24 * lowSun) * key + 1.1 * scatter + .86 * lamp);

    // The grain tile already has long threads. Limit their stretch
    // in metres so a longer gust carries more tufts, with continuous
    // phase where the volumes overlap.
    let repeats = max(select(2.8, 1.4, nearBed), span / select(select(19., 8., tier < 1.5), 3.6, nearBed));
    let flow = vec4f(u * repeats - .40 * age + 37. * seed, repeats * radii.x / span, 19. * seed, thickness);
    let sun = frame.sun.xyz * basis * lit * sunFactor;
    let pixel = 2. * length(p) * length(frame.inverse[1].xyz) * frame.viewport.w;
    let tilePerMetre = max(select(.65, .70, nearBed) / halfW, .54 / halfH);
    let lod = log2(max(1., f32(textureDimensions(crumbs, 0).y) * pixel * tilePerMetre));
    return Spindrift(quad, tangent / radii.x, lateral / halfW, nSlope / halfH, (-p * basis) / radii,
        flow, core, rim, sun, vec3f(halfW, lod, tier));
}

// Falling powder and its lingering wisps use a broad depth fade.
fn clearance(t: Drift) -> f32 {
    let d = .06 / max(t.pos.z, 1e-5);
    let scene = .06 / max(textureLoad(zbuf, vec2i(t.pos.xy), 0), 1e-5);
    return smoothstep(0., t.fade, scene - d);
}

// Sample the same stream coordinates in neighbouring volumes, curling the
// cross-section so the thin threads peel away over the denser body.
fn driftGrains(t: Spindrift, q: vec3f, mass: f32) -> vec4f {
    let phase = t.flow.x + t.flow.y * q.x;
    // Keep the nearest grains together through the height of the sheet.
    // Leave gaps between the threads so the tracks still show through.
    let nearBed = t.sampling.z < .5;
    let crosswind = q.y * (select(.57, .62, nearBed) + .20 * q.z) + select(.42, .23, nearBed) * q.z;
    let thread = textureSampleLevel(crumbs, wrap, vec2f(phase + .11 * q.z, t.flow.z + crosswind), t.sampling.y);
    let body = select(.24, .075, nearBed) + select(.99, 1.88, nearBed) * smoothstep(select(.19, .32, nearBed), .75, thread.x);
    let lace = select(1.45, 1.88, nearBed) * smoothstep(.50, .87, thread.x + .12 * (thread.y - .5));
    let fringe = smoothstep(.28, .95, abs(q.y) + .68 * q.z);
    let alpha = 1. - exp(-mass * mix(body, lace, .90 * fringe));
    let glow = smoothstep(-.41, .70, .76 * q.z + .68 * dot(q, t.sun) + .09 * thread.x);
    return vec4f(mix(t.core, t.rim, glow) * alpha, alpha);
}

@fragment fn drift_paint(t: Spindrift) -> @location(0) vec4f {
    let ndc = t.pos.xy * frame.viewport.zw * vec2f(2., -2.) + vec2f(-1., 1.);
    let view = lookAlong(ndc); // world displacement per metre of view depth
    let ray = view * mat3x3f(t.along, t.across, t.up);
    let unit = length(ray);
    let dir = ray / unit;
    let closest = -dot(t.origin, dir);
    let offset = fma(dir, vec3f(closest), t.origin);
    let rim = 1. - dot(offset, offset);
    if rim <= .0 {
        discard;
    }
    let chord = sqrt(rim);
    let start = max(-chord, .06 * unit - closest);
    let scene = .06 / max(textureLoad(zbuf, vec2i(t.pos.xy), 0), 1e-5);
    let end = min(chord, scene * unit - closest);
    let halfChord = .5 * (end - start);
    let path = clamp(length(view) / (unit * t.sampling.x), .53, DRIFT_MAX_PATH);
    let mass = halfChord * rim * t.flow.w * path;
    if mass * rim < DRIFT_MIN_MASS {
        discard;
    }
    // Shortening the visible chord fades the volume into the snow and keeps
    // occluded snow behind the skier. At distance evaluate detail once, using
    // the same integrated mass as the two samples in the closer tiers.
    let mid = .5 * (start + end);
    if t.sampling.z > 1.5 {
        let weight = 2. * mass * max(0., rim - mid * mid - halfChord * halfChord / 3.);
        return driftGrains(t, offset + mid * dir, weight);
    }
    let at = mid + vec2f(-.57735, .57735) * halfChord;
    let weights = mass * max(vec2f(0.), rim - at * at);
    let front = driftGrains(t, offset + at.x * dir, weights.x);
    let back = driftGrains(t, offset + at.y * dir, weights.y);
    return front + (1. - front.a) * back;
}

// Clip rings are centred ahead of the eye. A front passing behind it
// must change rings before any vertex samples the opposite, wrapped edge.
// Otherwise even an offscreen triangle can throw a long shadow.
fn slideBed(p: vec2f) -> vec3f {
    let world = frame.eye.xz + p;
    var l = 0;
    while l < 9 {
        let level = frame.levels[l];
        let local = (world - .025) / level.z - level.xy;
        if all(abs(local) < vec2f(54.)) {break;}
        l++;
    }
    let sample = slopeSample(p,l);
    return vec3f(sample.x + dug(world,l),sample.yz);
}

fn loadScale(kg: f32) -> f32 {
    return min(1.17, pow(max(.0, kg) / 14., 1. / 3.));
}

fn skiSpan(size: f32) -> vec2f {
    return vec2f(.92,1.52) * (.38 + .62 * size);
}

// Leave a sheltered patch along the torso and just below the shoulders.
// The spare pair after the three heads holds the hip and chest.
fn shelter(xz: vec2f, along: vec2f, motion: f32) -> f32 {
    if motion > 0. {return 1.;}
    let hip = sources[slideBase()+6u];
    let chest = sources[slideBase()+7u];
    if chest.w == 0. {return 1.;}
    let spine = chest.xz - hip.xz;
    let q = xz - hip.xz;
    let d = q - spine * saturate(dot(q,spine)/max(.001,dot(spine,spine)));
    let lee = d - along*clamp(dot(d,along),0.,.28);
    return smoothstep(.30,.70,length(lee));
}

// Positive motion is a short ski roll. On a release, -motion is
// the fraction of the crest that has settled into the terrain.
fn bankHeight(size: f32, motion: f32) -> f32 {
    return .15 * size * (1. + min(0.,motion));
}

// A stack of soft banks with different centres and lengths keeps the
// light off a single continuous crest. Positive y is downhill. Each
// bank joins the slope with zero height and zero slope at its edge.
fn rollBank(uv: vec2f, centre: vec2f, span: vec2f) -> f32 {
    let d = (uv - centre) / span;
    let h = saturate(1. - dot(d,d));
    return h * h;
}

fn swell(uv: vec2f, phase: f32, t: f32) -> f32 {
    let roll = phase + t * 2.6;
    let x = uv.x + .082 * sin(5.8 * uv.y - roll);
    let y = uv.y + .058 * sin(6. * x + roll) - .031 * sin(13. * x - roll);
    let p = vec2f(x,y);
    let nudge = .12 * sin(roll);
    let body = rollBank(p, vec2f(nudge,.38), vec2f(.85,.59));
    let r = rollBank(p, vec2f(.41,.21 + nudge), vec2f(.48,.72));
    let l = rollBank(p, vec2f(-.38,.32 - nudge), vec2f(.53,.52));
    let tail = rollBank(p, vec2f(-nudge,-.16), vec2f(.64,.81));
    // Crests advance over the top and disappear under the nose.
    let crest = 12. * y - 7. * t + phase;
    let folds = .93 + .20 * sin(crest + 2. * sin(x*7.))
        + .14 * sin(x*18. - crest*.57) + .12 * sin(x*21. + y*15. - roll*2.);
    let rim = 1. - smoothstep(.81,1.,max(abs(uv.x),abs(uv.y)));
    return rim * folds * (.63*body + .48*l + .43*r + .27*tail);
}

// The three noses roll over a thinner, torn sheet. The centreline
// passes through the last cut, the middle of the runnel and its tail.
struct Sheet {
    xz: vec2f,
    height: f32,
    flow: vec2f,
}

fn slideSheet(id: u32, uv: vec2f, head: vec2f, along: vec2f, size: f32) -> Sheet {
    let path = sources[slideBase()+8u+id];
    let load = sources[slideBase()+11u][id];
    let across = vec2f(-along.y,along.x);
    let phase = f32(id)*2.39;
    let t = frame.eye.w;
    let width = (.39+.55*size)*(.51+.49*load);
    let back = .5*(1.-uv.y);
    let reach = length(path.zw);
    let bow = 4.*(path.xy-.5*path.zw);
    let offset = back*(path.zw+(1.-back)*bow) + along*(.60-.95*back)*width;
    // Grains behind the lip lag the nose. Different strips catch
    // and roll over one another as they run downhill.
    let lag = back*(reach+.95*width);
    let x = uv.x;
    let drift = lag-.54*t+phase;
    let side = x+.09*sin(4.*drift)+.05*sin(8.*drift+phase);
    let y = drift + .13*sin(6.*side+phase) + .054*sin(15.*x+t);
    let roll = sin(7.*y)+.55*sin(12.*y+8.*x+phase)+.32*sin(22.*x-5.*y);
    let rim = .84-.22*back+.12*roll;
    let nose = lag - width*(.18+.48*side*side+.084*sin(12.*x+t*2.));
    let lip = smoothstep(.0,.16,nose)*(1.-smoothstep(.16,.65,nose));
    let edge = smoothstep(-.13,.10,rim-abs(side))*smoothstep(0.,.16,nose)
        * (1.-smoothstep(.56+.12*roll,1.,back))*(1.-smoothstep(.91,1.,abs(x)));
    // Shear stretches the tail into streaks. Most of the tumbling
    // happens on the nose and the two outer shoulders.
    let churn = max(1.-smoothstep(.32,1.3,lag),smoothstep(.38,.85,abs(side)));
    let streak = sin(16.*side+drift) + .54*sin(30.*side-2.*drift);
    let h = edge*((.69+mix(.10*streak,.26*roll,churn))*(1.-.27*back)+lip*.48);
    return Sheet(head+offset+across*(x*width),h*(.55+.45*load),vec2f(x*width,-drift));
}

struct Front {
    @builtin(position) pos: vec4f,
    @location(0) p: vec3f,
    @location(1) slope: vec2f,
    @location(2) height: f32,
    @location(3) flow: vec2f,
    @location(4) sheet: f32,
}

@vertex fn front(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32) -> Front {
    return waveVertex(i,id,false);
}

@vertex fn front_shadow(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32) -> @builtin(position) vec4f {
    // On a back slope the underside of the mesh is between the sun
    // and the bed. It cannot cast a shadow up through the snow.
    let bed = vec3f(-grid.lean.x,1.,-grid.lean.y);
    if sources[slideBase()+id*2u+1u].w <= 0. && dot(bed,frame.sun.xyz) <= 0. {return hidden();}
    return waveVertex(i,id,true).pos;
}

fn waveVertex(i: u32, id: u32, shadow: bool) -> Front {
    let at = slideBase() + id*2u;
    let head = sources[at];
    if head.w <= 0. {return Front(hidden(),vec3f(0.),vec2f(0.),0.,vec2f(0.),0.);}
    let along = normalize(sources[at+1u].xz + vec2f(.0001,0.));
    let across = vec2f(-along.y, along.x);
    // 32 square cells on a side, indexed in wave_indices.
    let uv = vec2f(vec2u(i%33u, i/33u)) / 16. - 1.;
    let size = loadScale(head.w);
    let motion = sources[at+1u].w;
    let shallow = motion > .5;
    let span = skiSpan(size);
    let phase = f32(id)*2.39;
    var layer: Sheet;
    if shallow {
        let offset = (uv - vec2f(0.,.53)) * span;
        layer = Sheet(head.xz + across*offset.x + along*offset.y,
            swell(uv,phase,frame.eye.w), uv - vec2f(phase,.52*frame.eye.w));
    } else {
        layer = slideSheet(id,uv,head.xz,along,size);
    }
    let xz = layer.xz;
    let height = bankHeight(size,motion)*shelter(xz,along,motion);
    let h = height*layer.height;
    let bed = slideBed(xz);
    let rise = select(h, .88*h-.027, shadow);
    let p = vec3f(xz.x,bed.x+rise,xz.y);
    // Interpolate the slope of the swell instead of lighting each
    // triangle separately. At the edge only the bed normal remains.
    var slope = bed.yz;
    if !shadow && shallow && h > 0. {
        let dx = swell(uv+vec2f(.06,0.),phase,frame.eye.w) - swell(uv-vec2f(.06,0.),phase,frame.eye.w);
        let dy = swell(uv+vec2f(0.,.06),phase,frame.eye.w) - swell(uv-vec2f(0.,.06),phase,frame.eye.w);
        let tilt = height*vec2f(dx,dy)/(.12*span);
        slope += (across*tilt.x+along*tilt.y)*(.89*smoothstep(.0,.062,h));
    }
    return Front(onScreen(p),p,slope,h,layer.flow,select(1.,0.,shallow));
}

// Light from the intact bed scatters into a loose layer. In a fold,
// the warm key gives way to light from the sky and surrounding snow.
fn powderLight(bed: vec3f, n: vec3f, lit: f32, fold: f32) -> vec3f {
    let sky = frame.ambient.rgb;
    let key = frame.direct.rgb * lit;
    let light = sky * skyOn(n) + key * sunOn(dot(n,frame.sun.xyz));
    let beside = sky * skyOn(bed) + key * sunOn(dot(bed,frame.sun.xyz));
    let warm = saturate(2.*sunOn(dot(bed,frame.sun.xyz))*sunshine()*lit);
    let blue = mix(vec3f(.45,.64,1.08),vec3f(.27,.46,.84),warm);
    let hollow = blue * dot(beside,vec3f(.30,.50,.20));
    return vec3f(.89,.972,1.) * mix(mix(beside,light,.67)*1.21,hollow,fold);
}

@fragment fn front_paint(f: Front) -> Paint {
    let grain = textureSample(crumbs, wrap, f.flow * vec2f(2.7,mix(2.7,.82,f.sheet)));
    let bubbles = textureSample(crumbs, wrap, f.flow.yx * .48);
    let dust = textureSample(crumbs, wrap, f.flow * 12.2);
    // The bank is opaque. Where it comes down to the bed it crumbles into
    // lumps and then grains. The cut-up bed is finer than the bank's own
    // grid, so measure from it here: it comes through without an outline.
    let clear = min(f.height, f.p.y - slideBed(f.p.xz).x);
    let lumps = .5*bubbles.x + .3*grain.x + .2*dust.x;
    let weight = smoothstep(-.12,.12, smoothstep(.002,mix(.09,.019,f.sheet),clear) - .12 - .76*lumps);
    let face = normalize(cross(dpdx(f.p),dpdy(f.p)));
    let samples = covered(weight*mix(1.,smoothstep(.0,.075,clear),f.sheet), hash(floor(f.pos.xy)));
    if samples == 0u {discard;}
    let tilt = .30*(grain.zw-.5) + .20*(bubbles.wz-.5) + .12*(dust.zw-.5);
    let base = vec3f(-f.slope.x, 1., -f.slope.y);
    let facing = face*sign(face.y);
    let n = normalize(mix(base,facing,.39*f.sheet) + vec3f(tilt.x,0.,tilt.y)*(1.+.24*f.sheet));
    let open = terrainLight(f.p);
    let lit = sunThrough(f.p,n,.5,open);
    if f.sheet > .5 {
        let bed = normalize(base);
        let sunward = dot(n-bed,frame.sun.xyz);
        let fold = smoothstep(.004,.050,clear)
            * (1.-smoothstep(.021,.147,f.height+.11*(lumps-.5)+.18*sunward));
        let sun = mix(lit,open,.66);
        let color = powderLight(bed,n,sun,fold) * (.944+.11*grain.y)
            + through(f.p,lit)*(.16*(1.-fold)) + warmLamps(f.p,n,.07);
        return Paint(vec4f(air(f.p,color),0.),samples);
    }
    let sky = frame.ambient.rgb * skyOn(n)
        + vec3f(.072,.071,.063)*(1.-lit)*(.58+.42*n.y)*sunshine();
    let key = frame.direct.rgb * sunOn(dot(n,frame.sun.xyz)) * lit;
    // Skylight struggles to get under a breaking lip and scatters
    // back through the ragged top. Keep the shadow cool in both lights.
    let crest = smoothstep(.022,.21,f.height * (.76+.46*bubbles.x));
    let scatter = mix(vec3f(.85,.91,.97),vec3f(1.12,1.16,1.21),crest);
    let snow = vec3f(.89,.972,1.) * (sky * scatter + key*(.92+.12*crest) + warmLamps(f.p,n,.07));
    let sparkle = .94 + .06*grain.y + .06*dust.x;
    return Paint(vec4f(air(f.p,snow*sparkle + through(f.p,lit)*(.18*crest)),0.),samples);
}

// Turn over loose chips as the sliding snow runs beneath them. Keep
// only the large ones in the distance. A few flakes stick together
// into bigger pieces, most are millimetres across.
@vertex fn roller(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32) -> Speck {
    let finger = id / 144u;
    let at = slideBase() + 2u*finger;
    let head = sources[at];
    let seed = fract((f32(id)+.5)*vec3f(.7548777,.5698403,.4142136));
    let thin = max(.55*frame.effects.w, smoothstep(10.,25.,length(head.xyz)));
    if head.w <= 0. || seed.x < .47*thin {
        return Speck(hidden(),vec2f(0.),vec3f(0.),vec3f(0.));
    }
    let velocity = sources[at+1u].xz;
    let along = normalize(velocity + vec2f(.0001,0.));
    let across = vec2f(-along.y,along.x);
    let cycle = seed.y + frame.eye.w*(1.2+seed.z*1.5);
    let age = fract(cycle);
    let random = fract(seed*vec3f(43.3,19.7,71.5) + floor(cycle)*vec3f(.39,.61,.77));
    let size = loadScale(head.w);
    let motion = sources[at+1u].w;
    let shallow = motion > .5;
    let span = skiSpan(size);
    let radius = select(.008+.102*seed.x*seed.x,.0035+.032*pow(seed.x,4.),shallow)*(.47+.58*size);
    let side = (random.y-.5)*1.81 + (random.z-.5)*age*.53;
    // A few clods shed speed and settle. The derivative of the lag
    // reaches the speed of the front, leaving these at rest in the cut.
    let shed = random.x < .44;
    let seconds = 1./(1.2+seed.z*1.5);
    let slowing = max(0.,age-.25);
    let drift = min(slowing,.50);
    let lag = select(.33*age,length(velocity)*seconds*(drift*drift+slowing-drift),shed);
    // A few fragments run ahead of the lip, then slip back underneath.
    let lead = .46*max(0.,1.-5.*random.z)*sin(3.14*age);
    var xz: vec2f;
    var relief: f32;
    if shallow {
        let off = vec2f(side,.17-.97*random.z) * span - vec2f(0.,lag);
        xz = head.xz + across*off.x + along*off.y;
        relief = swell(off/span+vec2f(0.,.53),f32(finger)*2.39,frame.eye.w);
    } else {
        // Clumps break off the lip or collect at the edges. Leave
        // the fine grains in the middle of the stream on the sheet.
        let edge = smoothstep(.32,.80,abs(side));
        if random.x > .37+.39*edge || seed.x < .29 {
            return Speck(hidden(),vec2f(0.),vec3f(0.),vec3f(0.));
        }
        let uv = vec2f(side,1.-mix(.54,1.50,edge)*random.z-.25*lag+.3*lead);
        let layer = slideSheet(finger,uv,head.xz,along,size);
        xz = layer.xz;
        relief = layer.height;
    }
    let bed = slideBed(xz);
    let gap = shelter(xz,along,motion);
    let h = gap*bankHeight(size,motion)*relief;
    // One ballistic hop and a shorter rebound before settling.
    let flight = .16+select(.09,.21,shallow)*random.x;
    let time = age*seconds;
    let hop = select(time,time-flight,time>flight);
    let duration = select(flight,flight*.48,time>flight);
    let bounce = 4.905*hop*max(0.,duration-hop);
    let p = vec3f(xz.x,bed.x+h+radius*.42+bounce*size*select(.36,1.,shallow),xz.y);
    let turn = seed.y*6.28 + (random.x-.5)*14.*age*(2.-age);
    let axis = vec2f(cos(turn),sin(turn));
    let q = QUAD[i];
    let thickness = select(.74+.24*random.y,.66+.34*random.y,shallow);
    let local = axis*q.x + vec2f(-axis.y,axis.x)*q.y*thickness;
    let corner = p+radius*(local.x*normalize(frame.inverse[0].xyz)+local.y*normalize(frame.inverse[1].xyz));
    let face = normalize(vec3f(-bed.y,1.,-bed.z) + vec3f(axis.x,.1,axis.y)*.32);
    let lit = openSun(p);
    var color = snowLight(face,lit,0.,.24,.26) * (.83+.18*random.z);
    if !shallow {
        color = powderLight(normalize(vec3f(-bed.y,1.,-bed.z)),face,lit,.06);
    }
    let cover = gap*smoothstep(0.,.09,age)*(1.-smoothstep(.78,1.,age))*smoothstep(0.,1.,head.w);
    return Speck(onScreen(corner),q,air(p,color),vec3f(cover,select(-1.-random.x,random.x,shallow),turn));
}

// The wetter, packed chips thrown by an edge can hold a sharp face.
// A loose clump in the slide has already started breaking apart.
@fragment fn roller_paint(t: Speck) -> Paint {
    // A negative seed marks a rounded clump from the sheet.
    let loose = t.how.y < 0.;
    let seed = select(t.how.y,-1.-t.how.y,loose);
    let grain = textureSample(crumbs,wrap,t.uv*.36+seed*7.);
    let broken = textureSample(crumbs,wrap,t.uv.yx*.082+seed*3.);
    let seam = .55 + .37*seed - abs(t.uv.x + .36*t.uv.y);
    let dome = .76 - dot(t.uv,t.uv);
    let noise = .40*(grain.x-.5) + .65*(broken.x-.5);
    let h = select(min(dome,seam)+noise,dome+.39*noise,loose);
    let spread = max(select(.03,.35,loose), .52*fwidth(h));
    let coverage = smoothstep(-spread,spread,h);
    let samples = covered(coverage*t.how.x, seed);
    if samples == 0u {discard;}
    // The silhouette tumbles, the light stays above the chips.
    let up = dot(t.uv,vec2f(sin(t.how.z),cos(t.how.z)));
    if loose {
        let shade = mix(vec3f(.38,.63,1.),vec3f(1.21),smoothstep(-.57,.41,up+.26*h));
        return Paint(vec4f(t.color * shade,0.),samples);
    }
    let face = .72 + .22*grain.y + .25*sqrt(saturate(h)) + .28*up;
    let shade = mix(vec3f(.85,.93,1.),vec3f(1.),smoothstep(-.5,.34,up));
    return Paint(vec4f(t.color * shade * face,0.),samples);
}

// Only a little dust comes off the breaking lip. It settles before the clods.
@vertex fn tumble(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32) -> Drift {
    let at = slideBase() + 2u*(id/32u);
    let head = sources[at];
    let motion = sources[at+1u];
    // A thin layer stays down on easier slopes. When it breaks up on
    // steep ground, fine grains spread along the cut above the bank.
    let skin = max(0.,motion.w-1.);
    let release = motion.w <= 0.;
    let loft = select(skin,.32*smoothstep(-.67,0.,motion.w),release);
    if head.w <= 0. || loft <= 0. {return noDrift();}
    let v = motion.xyz;
    let along = normalize(v.xz + vec2f(.0001,0.));
    let across = vec2f(-along.y,along.x);
    let seed = fract(f32(id)*vec3f(.618034,.41421,.7398)+.31);
    let age = fract(seed.y+frame.eye.w*(1.32+.2*seed.z));
    let size = (.38 + .62*loadScale(head.w))*(1.+.38*skin);
    // Shed grains all along the moving cut. Starting them all at its
    // tip leaves equally spaced puffs at high ski speeds.
    let speed = length(v.xz);
    let tail = skin*seed.z*seed.z*min(3.,.65*speed);
    let back = select(.20+tail+age*age*min(4.1,.97*speed),.03+.58*age*age,release)*size;
    let offset = across*((seed.x-.5)*size*(1.78+.87*age))-along*back;
    // Fines drift away from the front as they slow. Use the gust
    // crossing their path, without changing the phase of the roll.
    let breeze = frame.look.yz * gust(head.xz + offset);
    let lift = smoothstep(2.,15.,length(breeze));
    let xz = head.xz + offset + breeze * (select(.24-.10*skin,.018,release)*age*age);
    let r = select(.26+.42*age+.21*seed.z,.09+.13*age+.07*seed.z,release)*size;
    let h = select(.19+(.28+.36*lift)*sin(3.14*age)+.17*seed.x-.16*age,
                   .09+.12*sin(3.14*age),release)*size;
    let p = vec3f(xz.x,slideBed(xz).x+h,xz.y);
    let q = QUAD[i];
    let turn = seed.x*6.+age;
    let tangent = vec2f(cos(turn),sin(turn));
    let local = tangent*q.x+vec2f(-tangent.y,tangent.x)*q.y;
    let corner = p+r*(local.x*normalize(frame.inverse[0].xyz)+local.y*normalize(frame.inverse[1].xyz));
    let lit = openSun(p);
    let bed = normalize(vec3f(-grid.lean.x,1.,-grid.lean.y));
    let color = snowLight(bed,lit,0.,.92,.8)+through(p,lit)*.45;
    let clear = smoothstep(1.+skin,2.5+3.*skin,length(p));
    let opacity = shelter(xz,along,motion.w)*loft*smoothstep(0.,1.8-1.05*skin,head.w)*clear;
    let veil = .29*smoothstep(0.,.10,age)*(1.-smoothstep(.32,1.,age));
    let tile = vec3f(seed.xy * 13. + q * .42, 0.);
    return Drift(onScreen(corner), q, tile, vec4f(air(p, color * (1.13+.13*skin)), opacity * veil), .14);
}

@fragment fn tumble_paint(t:Drift) -> @location(0) vec4f {
    let tex = textureSample(crumbs,wrap,t.tile.xy);
    return powder(t, .15+1.35*tex.x);
}

@fragment fn shaken_paint(t:Drift) -> @location(0) vec4f {
    let tex = textureSample(crumbs,wrap,t.tile.xy);
    return powder(t, .61+.22*tex.x+.21*tex.y);
}

fn powder(t: Drift, density: f32) -> vec4f {
    let inside = saturate(1.-dot(t.uv,t.uv));
    let alpha = t.tint.a*inside*inside*density*clearance(t);
    return vec4f(t.tint.rgb,1.)*alpha;
}

// A branchful leaves together. Split it along a few seams first. The
// crumbs drift apart more slowly than the powder picked up by the wind.
@vertex fn falling(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32) -> Speck {
    let at = slideBase() - 3u*(id/24u+1u);
    let core = sources[at];
    let age = sources[at+1u].w;
    let info = sources[at+2u];
    if age >= info.x+.5 {
        return Speck(hidden(),vec2f(0.),vec3f(0.),vec3f(0.));
    }
    let k = f32(id%24u);
    let seed = fract((k+info.z)*vec3f(.7548777,.5698403,.4142136));
    let split = smoothstep(.055,.33,age);
    let wide = clamp(sqrt(core.w),.4,1.8);
    let radius = (.013+.042*seed.x*seed.x)*wide*(1.-.26*split);
    let v = fract((floor(k*.25)+info.z)*vec3f(.5698,.235,.7548))-.5;
    let off = (v*(.12+.42*age)+(seed-.5)*(.085+.20*split))*wide
        + vec3f(0., (.5-seed.x)*min(age,.6)*.7, 0.);
    // The centre stops at its landing, but the clumps have separated
    // by then. Let each finish its own fall onto the local snow.
    var p = core.xyz + off;
    p.y -= 4.905 * max(0., age*age - info.x*info.x);
    let rest = ground(p.xz) + .35 * radius;
    let sunk = max(0., rest - p.y);
    let flying = sqrt(max(0., age*age - sunk/4.905));
    let loose = 1. - smoothstep(0., .065 + .08*seed.y, age - flying);
    if loose == 0. {
        return Speck(hidden(),vec2f(0.),vec3f(0.),vec3f(0.));
    }
    p.y = max(rest, p.y);
    let turn = seed.z*6.28 + (seed.y-.5)*flying*13.;
    let axis = vec2f(cos(turn),sin(turn));
    let q = QUAD[i];
    let local = axis*q.x + vec2f(-axis.y,axis.x)*q.y*(.64+.35*seed.y);
    let corner = p+radius*(local.x*normalize(frame.inverse[0].xyz)+local.y*normalize(frame.inverse[1].xyz));
    let face = normalize(vec3f(axis.x,1.18,axis.y));
    let lit = openSun(p);
    let color = snowLight(face,lit,0.,.05,.1) * (.76+.16*seed.z);
    let cover = smoothstep(0.,.05,age)*loose*(1.-smoothstep(.35,.5,age-info.x))*smoothstep(.15,.55,length(p));
    return Speck(onScreen(corner),q,air(p,color),vec3f(cover,seed.x,1.));
}

// In the veil, without writing a hard edge into the depth used to
// composite it. Otherwise each clod punches a hole through its own mist.
@fragment fn falling_paint(t: Speck) -> @location(0) vec4f {
    let flake = textureSample(crumbs,wrap,t.uv*.27+t.how.y*8.).x;
    let cut = chip(t.uv, t.how.y);
    let depth = mix(cut.x,.75-length(t.uv),.48) + .28*(flake-.5);
    let inside = smoothstep(-.16,.26,depth);
    let color = t.color * (.79+.13*flake+.21*depth+.13*dot(t.uv,vec2f(.4,.7)));
    let d = .06/max(t.pos.z,.00001);
    let scene = .06/max(textureLoad(zbuf,vec2i(t.pos.xy),0),.00001);
    return vec4f(color,1.)*(t.how.x*inside*smoothstep(0.,.035,scene-d));
}

@vertex fn shaken(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32) -> Drift {
    let at = slideBase() - 3u*(id/3u+1u);
    let core = sources[at];
    let wind = sources[at+1u];
    let info = sources[at+2u];
    let seed = fract((f32(id%3u)+info.z)*vec3f(.33333,.41421,.7398));
    let age = wind.w;
    // The fines start at the same height, fall more slowly and keep
    // settling after the core has reached the ground.
    let flight = min(age,info.x);
    let dust = min(info.x,age*(.35+.58*seed.x));
    let lift = max(0.,4.905*(flight*flight-dust*dust));
    let swept = age-dust;
    let p = core.xyz+vec3f(0.,lift,0.)+wind.xyz*(.5*swept*swept/(1.+swept))
        + (seed.yzx-.5)*(.22+.44*age);
    // Limit screen area when several loads cross the lens together.
    let r = min((.24+.11*seed.y+.17*age)*clamp(sqrt(core.w),.6,1.35),.14*length(p));
    let q = QUAD[i];
    let corner = p+r*(q.x*normalize(frame.inverse[0].xyz)+q.y*normalize(frame.inverse[1].xyz)*(1.+.64*flight));
    let lit = openSun(p);
    let color = snowLight(vec3f(0.,1.,0.),lit,0.,.92,.8)+through(p,lit)*.45;
    let opacity = .41*smoothstep(.65,1.7,length(p))*smoothstep(0.,.13,age)*(1.-smoothstep(info.x*.86,info.x+.67,age));
    let roll = seed.z*6.28 + .8*age;
    let axis = vec2f(cos(roll), sin(roll));
    let tile = seed.xy*13. + 1.24*(axis*q.x + vec2f(-axis.y,axis.x)*q.y);
    return Drift(onScreen(corner), q, vec3f(tile, 0.), vec4f(air(p, color * 1.02), opacity), .14);
}
