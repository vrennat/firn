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
        return open * light;
    }
    return open;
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

fn body(i: u32, f: Puff, right: vec3f, up: vec3f) -> Soft {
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
    let flow = vec2f(dot(f.v.xyz, right), dot(f.v.xyz, up));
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
    out.tile = q * vec2f(.3 * long, 1.) * r / TILE + vec2f(f.info.y * 17.3, f.info.y * 41.7 + f.info.x * 9.1);
    // Finer near the camera, where it would turn into flakes.
    let near = clamp(length(p) / 3.6, .3, 1.);
    out.grain = q * vec2f(.55 * long, 1.) * r / (.55 * TILE * near) + vec2f(f.info.y * 31.7, f.info.y * 11.3 + f.info.x * 5.3);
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
    var out = body(i, f, normalize(frame.inverse[0].xyz), normalize(frame.inverse[1].xyz));
    if out.how.x >= .01 {
        out.light.w *= openSun(f.p.xyz);
    }
    return out;
}

// The same puffs seen from the sun.
@vertex fn puff_shadow(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> Soft {
    // Half of them, each twice as thick, make the same shadow.
    var f = puffs[instance];
    if fract(f.info.y * 37.3) < .5 {
        return nothing();
    }
    // Not cut off where the near map ends.
    let q = frame.lights[0] * vec4f(f.p.xyz, 1.);
    f.info.x *= 2. * smoothstep(.97, .7, max(abs(q.x), abs(q.y)));
    let x = normalize(cross(frame.sun.xyz, vec3f(0., 1., 0.)));
    return body(i, f, x, cross(x, frame.sun.xyz));
}

// Optical depth of a puff at a point of it. `thread` is how much snow flies along this line of
// the finger. There is no outline: it only gets thinner, sooner between the threads.
fn depth(t: Soft, thread: f32) -> f32 {
    let inside = max(0., 1. - dot(t.uv, t.uv));
    let touch = smoothstep(-.03, .09, t.over);
    return t.how.x * 3.3 * inside * inside * mix(1., .42 + 1.35 * thread, .45 + .22 * t.how.y) * touch;
}

@fragment fn mask(t: Soft) {
    let thread = textureSample(crumbs, wrap, t.tile).x;
    // Snow in the air lets part of the light through, a thin veil nearly all.
    if smoothstep(.1, .9, 1. - exp(-.9 * depth(t, thread))) < .02 + .98 * hash(floor(t.pos.xy) + t.how.y * 97.) {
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
    // In the shade the snow already gets the blue light of the sky. Only
    // brighten sunlit grains and the translucent edges of a plume.
    let sky = frame.ambient.rgb * skyOn(m) * (1. + .13 * lit + .25 * thin)
        + vec3f(.072, .071, .063) * (1. - lit) * (.58 + .42 * m.y) * daylight();
    // On its way through, warm light turns white.
    let white = mix(frame.direct.rgb, vec3f(dot(frame.direct.rgb, vec3f(.3, .5, .2))), .45);
    let key = white * lit * mix(least, 1., smoothstep(-.4, .8, dot(n, frame.sun.xyz)));
    return (sky + key) * (vec3f(.89, .972, 1.) - wet * vec3f(.19, .18, .14));
}

// Sunlight on the side of thrown snow that faces away from the sun, more when one looks toward it.
fn behind(p: vec3f) -> f32 {
    return mix(.5, .95, smoothstep(-.6, .5, dot(normalize(p), frame.sun.xyz)));
}

// Fine snow sends most of the light on the way it came, so against the sun a veil lights up.
fn through(p: vec3f, lit: f32) -> vec3f {
    let ahead = saturate(dot(normalize(p), frame.sun.xyz));
    return frame.direct.rgb * lit * (.12 * ahead + .75 * pow(ahead, 6.));
}

@fragment fn puff_paint(t: Soft) -> @location(0) vec4f {
    let tex = textureSample(crumbs, wrap, t.tile);
    // Keep soft cohesive snow texture even in thin veils without harsh static speckling.
    let fine = smoothstep(.15, .85, textureSample(crumbs, wrap, t.grain).y);
    var share = 1. - exp(-depth(t, tex.x) * (.72 + .45 * fine));
    if share < .004 {
        discard;
    }
    // Soft-particle depth fade across all 4 MSAA depth samples: crisp edges
    // around poles/skis and smooth blending into rocks, trees, rails and pipe walls.
    let hi = vec2i(textureDimensions(zbuf)) - 1;
    let tc = clamp(vec2i(t.pos.xy), vec2i(0), hi);
    let fragD = .06 / max(t.pos.z, 1e-5);
    let fadeRange = max(.09, t.radius * .45);
    var vis = 0.;
    for (var s = 0; s < 4; s++) {
        let sz = textureLoad(zbuf, tc, s);
        let sceneD = .06 / max(sz, 1e-5);
        vis += smoothstep(0., fadeRange, sceneD - fragD) * .25;
    }
    share *= vis;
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
    let thin = 1. - share;
    // Most of the light goes on nearly the way it came, so the side away from the sun is bright.
    let back = behind(t.p);
    let color = snowLight(n, sun, t.how.w, thin, back + .2 * low) * mix(.76, 1., t.sky)
        + through(t.p, sun) * (.3 + .7 * thin) * (1. - .5 * t.how.w)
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
    // Coverage, random number, 1 for a clod.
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
    if kind < SNOWFALL {
        let rest = ground(p.xz) + max(.004, .4 * r);
        let under = rest - p.y;
        if under > 0. {
            p.y = rest;
            v = vec3f(0.);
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
        cover *= clamp(r / least, .28, 1.);
        r = least;
    }
    let flow = vec2f(dot(v, right), dot(v, up));
    let speed = length(flow);
    var dir = flow / max(speed, .001);
    if clod || speed < .2 {
        let turn = random * 6.283 + select(0., frame.eye.w * (14. * random - 7.), speed >= .2);
        dir = vec2f(cos(turn), sin(turn));
    }
    // A short exposure draws each grain out along its path.
    let trail = select(min(speed * .0035, .045), min(speed * .0014, .4 * r), kind == SNOWFALL) * f32(!clod);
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
    let flash = smoothstep(.93, 1., spin) * min(1., 3. * pixel / r);
    color += vec3f(1., .96, .84) * lit * f.v.w * 5. * flash * frame.direct.w / 16.;
    return Speck(onScreen(corner), q, air(p, color), vec3f(cover, random, f32(clod)));
}

@fragment fn grain_paint(t: Speck) -> Paint {
    var inside = 1. - smoothstep(.55, 1.05, dot(t.uv, t.uv));
    var color = t.color;
    if t.how.z > .5 {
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

struct Drift {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) tile: vec2f,
    @location(2) @interpolate(flat) tint: vec4f,
}

// The nearest sample alone steps up and down as the snow moves. Continue
// along its tangent to the wisp, including on the coarse rings.
fn driftHeight(p: vec2f) -> f32 {
    let far = max(abs(p.x), abs(p.y));
    var l = 0;
    while l < 9 && far > 54. * frame.levels[l].z {l++;}
    let level = frame.levels[l];
    let texel = (frame.eye.xz + p - .025) / level.z;
    let cell = round(texel);
    let base = textureLoad(terrain, vec2i(cell) & vec2i(127), l, 0);
    return base.x + level.w + dot(base.yz, (texel-cell)*level.z);
}

@vertex fn drift(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32) -> Drift {
    let empty = Drift(hidden(), vec2f(0.), vec2f(0.), vec4f(0.));
    let source = sources[1u + 2u*(id/4u)];
    let site = sources[2u + 2u*(id/4u)];
    let hip = sources[0];
    let mean = frame.look.yz;
    let speed = length(mean);
    let along = mean / max(.01, speed);
    let across = vec2f(-along.y,along.x);
    let seed = site.y;
    let crest = max(0.,site.x);
    let life = 1.24 + .78*seed;
    let age = fract(frame.eye.w/life + seed*17. - .087*f32(id%4u));
    let distance = age*life*min(14.,speed*(.58+.34*seed));
    let curl = sin(distance*.72 + seed*43. + frame.eye.w*1.4);
    var xz = source.xy + along*distance + across*(curl*.24 + age*.45*sin(seed*31.));
    let local = gust(xz);
    let pull = speed * local * (1.+.35*site.x) * (1.-.72*site.w);
    let teased = .18 * smoothstep(.35,.88,crest) * smoothstep(1.,1.14,local) * smoothstep(1.4,2.4,pull);
    let lift = max(teased,smoothstep(source.z-.5,source.z+5.,pull));
    let front = smoothstep(.72,1.4,local);
    var density = source.w*lift*(.14+.86*front)*hip.w;
    density *= smoothstep(0.,.14,age)*(1.-smoothstep(.58,1.,age));
    density *= smoothstep(1.8,5.,length(xz));
    if density < .012 {return empty;}
    let off = xz-hip.xz;
    let part = dot(off,across);
    let behindSkier = dot(off,along);
    let gap = (1.-smoothstep(.12,1.,abs(part)))*(1.-smoothstep(.2,2.6,abs(behindSkier-.36)));
    xz += across*gap*clamp(part*6.,-1.,1.)*.78;
    density *= 1.-.78*gap;
    let y = driftHeight(xz);
    // Carry some height off a lip. Fines settle slowly through the sheltered air.
    let fall = max(0.,site.z-y-.24*distance);
    let lee = min(2.3,fall)*(.35+.62*crest)*(1.-smoothstep(.45,1.,age));
    let radius = .11+.16*seed + .105*lift + .34*lee;
    let p = vec3f(xz.x,y+.06+radius*(.25+.17*curl)+lee,xz.y);
    if straight(p).w < .5 {return empty;}
    let right = normalize(frame.inverse[0].xyz);
    let up = normalize(frame.inverse[1].xyz);
    let slope = (driftHeight(xz+along*.65)-driftHeight(xz-along*.65))/1.3;
    let v = vec3f(along.x,slope/(1.+lee),along.y);
    let flow = vec2f(dot(v,right),dot(v,up));
    let axis = normalize(flow+vec2f(.0001,0.));
    let q = QUAD[i];
    let lengthwise = radius + (1.1+.68*seed)*min(1.,length(flow));
    let corner = p+(axis.x*right+axis.y*up)*lengthwise*q.x + (axis.x*up-axis.y*right)*radius*q.y;
    let lit = openSun(p);
    let color = snowLight(vec3f(0.,1.,0.),lit,0.,1.,.8)+through(p,lit);
    let tile = vec2f(q.x*.64 + seed*37.,q.y*.7+seed*19.+curl*.09);
    return Drift(onScreen(corner), q, tile, vec4f(air(p,color*1.29),density*.74));
}

@fragment fn drift_paint(t: Drift) -> @location(0) vec4f {
    let tex = textureSample(crumbs,wrap,t.tile);
    let inside = saturate(1.-dot(t.uv,t.uv));
    let depthHere = .06/max(t.pos.z,.00001);
    let groundDepth = .06/max(textureLoad(zbuf,vec2i(t.pos.xy),0),.00001);
    let alpha = t.tint.a * inside * inside * (.14+1.45*tex.x+.38*tex.y) * smoothstep(0.,.18,groundDepth-depthHere);
    return vec4f(t.tint.rgb,1.)*min(.8,alpha);
}

// Three fingers, each with a rolling nose, a tail of fines and skipping
// chips. Their centres and loads come from snow/sluff.rs, even on a seek.
@vertex fn tumble(@builtin(vertex_index) i: u32, @builtin(instance_index) id: u32) -> Drift {
    let at = arrayLength(&sources)-6u+2u*(id/48u);
    let head = sources[at];
    if head.w <= 0. {return Drift(hidden(),vec2f(0.),vec2f(0.),vec4f(0.));}
    let v = sources[at+1u].xyz;
    let along = normalize(v.xz + vec2f(.0001,0.));
    let across = vec2f(-along.y,along.x);
    let k = f32(id);
    let seed = fract(k*vec3f(.618034,.41421,.7398) + .31);
    let chiplet = id%48u > 26u;
    let roll = frame.eye.w*(5.+seed.z*6.) + k*3.7;
    let size = clamp(sqrt(head.w*.38),.72,1.18);
    let back = seed.y*seed.y*1.45;
    let off = along * (.18-back+.09*cos(roll)) + across*((seed.x-.5)*.61+.07*sin(roll));
    let xz = head.xz + off*size;
    let r = select(.18+.18*seed.z,.028+.059*seed.z,chiplet)*size;
    let h = .045 + (.13+.12*seed.y)*abs(sin(roll)) + .1*r;
    let p = vec3f(xz.x, driftHeight(xz)+h*size, xz.y);
    let q = QUAD[i];
    let corner = p+r*(q.x*normalize(frame.inverse[0].xyz)+q.y*normalize(frame.inverse[1].xyz));
    let lit = openSun(p);
    let color = snowLight(vec3f(0.,1.,0.),lit,0.,.64,.65)+through(p,lit);
    let opacity = smoothstep(0.,.65,head.w)*smoothstep(.7,2.,length(p))*(1.-.42*back);
    return Drift(onScreen(corner),q,seed.xy*13.+q*.34+vec2f(.03,.05)*roll,
        vec4f(air(p,color),opacity*select(1.,-1.,chiplet)));
}

@fragment fn tumble_paint(t:Drift) -> @location(0) vec4f {
    let tex = textureSample(crumbs,wrap,t.tile);
    let inside = 1.-dot(t.uv,t.uv)+.36*(tex.w-.5);
    let d = .06/max(t.pos.z,.00001);
    let scene = .06/max(textureLoad(zbuf,vec2i(t.pos.xy),0),.00001);
    let piece = t.tint.a<0.;
    let shape = select(.82*saturate(inside)*(.46+tex.y),smoothstep(.1,.32,inside),piece);
    let alpha = abs(t.tint.a)*shape*smoothstep(0.,.065,scene-d);
    let light = 1.12+.56*t.uv.y+.47*(tex.w-.5);
    return vec4f(t.tint.rgb*light,1.)*alpha;
}
