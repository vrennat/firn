// Clothes in the wind. What hangs loose swings in `character/cloth.rs` and arrives
// here as an offset for places around the skirt of the jacket. What is sewn tight
// ripples right here, in the wind over each part of the body.

struct Cloth {
    // Wind over each part of the body, m/s, in the frame of the hips.
    wind: array<vec4f, 20>,
    // How far the skirt hangs from where the body holds it: 16 places around,
    // from the front to the left, in 3 rings down to the hem.
    skirt: array<vec4f, 48>,
    // Of jacket and trousers: depth of the ripples, m, how close they are, rad/m,
    // where they have got to, rad, and how far the cloth fills with air, m.
    ripple: array<vec4f, 2>,
    // And how many ripples have passed since the start, up to the 1024 after which
    // the noise repeats.
    passed: vec4f,
    // Top and lower edge of the skirt, size of the body, pack on the jacket.
    span: vec4f,
    // The body as plain shapes, as if the hips had not moved: chest, seat, head, a spare,
    // then three places down each arm and each leg. w is how thick it is there.
    limbs: array<vec4f, 16>
}

struct Moved {
    by: vec3f,
    n: vec3f
}

// A ripple in cloth: broad hollows with sharper ridges between them. It rises to 1
// and sinks to -.2, as there is a body under it.
fn flap(t: f32) -> f32 {
    return .4 + .43 * sin(t + .55 * sin(t + .9)) + .17 * sin(1.75 * t + 2.1);
}

// How steeply it rises there, for each radian on.
fn climb(t: f32) -> f32 {
    return .43 * cos(t + .55 * sin(t + .9)) * (1. + .55 * cos(t + .9)) + .2975 * cos(1.75 * t + 2.1);
}

// One ring at `u` columns around, without a kink where columns meet.
fn ringAt(r: u32, u: f32) -> vec3f {
    let near = floor(u + .5);
    let f = u - near;
    let c = u32(near + 32.);
    let s = r * 16u;
    return skier.cloth.skirt[s + (c + 15u) % 16u].xyz * (.5 * (.5 - f) * (.5 - f))
        + skier.cloth.skirt[s + c % 16u].xyz * (.75 - f * f)
        + skier.cloth.skirt[s + (c + 1u) % 16u].xyz * (.5 * (.5 + f) * (.5 + f));
}

fn skirtAt(u: f32, v: f32) -> vec3f {
    let y = clamp(v, 0., 3.);
    let r = u32(min(floor(y), 2.));
    let low = ringAt(r, u);
    if r == 0u {
        return low * y;
    }
    return mix(ringAt(r - 1u, u), low, y - f32(r));
}

// `bind` is a place on the standing skier, `m` its way out there, `real` the turn
// that the bones give it, `n` the way out now. Only the place counts, never the cloth's own
// coordinates: those jump at seams, which would tear open.
fn blown(bind: vec3f, m: vec3f, real: vec4f, n: vec3f, slot: u32, j: vec4u, wt: vec4f) -> Moved {
    var out = Moved(vec3f(0.), n);
    let size = skier.cloth.span.z;
    if size == 0. || !(slot == 13u || slot == 9u || slot == 11u || slot == 12u) {
        return out;
    }
    let y = .14 + (bind.y - .14) / size;
    // Zips and linings of trousers too.
    let legs = slot == 13u || y < .8;
    let arm = j.x >= 6u && j.x <= 13u && j.x != 10u && j.x != 6u;
    let hips = skier.bones[0][0];
    let top = skier.cloth.span.x;
    let hem = skier.cloth.span.y;
    if !legs && !arm && y < top && hem < 1. {
        let u = atan2(bind.x, bind.z + .03 * size) * 2.546479;
        let v = (top - y) / (top - hem) * 3.;
        out.by = turned(hips, skirtAt(u, v));
        // Metres from place to place, around and down.
        let around = (skirtAt(u + .5, v) - skirtAt(u - .5, v)) / (.085 * size);
        let down = (skirtAt(u, v + .5) - skirtAt(u, v - .5)) / ((top - hem) * size / 3.);
        let a = u / 2.546479;
        let tilt = vec3f(cos(a), 0., -sin(a)) * dot(m, around) - vec3f(0., 1., 0.) * dot(m, down);
        out.n = normalize(turned(real, normalize(m - tilt)));
    }

    var wind = vec3f(0.);
    for (var i = 0; i < 4; i++) {
        wind += skier.cloth.wind[select(3u, j[i], j[i] < 20u)].xyz * wt[i];
    }
    wind = turned(hips, wind);
    let speed = dot(wind, wind);
    // Nothing moves at cuffs, belt, collar, armholes and zip, nor under a pack, a
    // glove or the jacket.
    var free = 0.;
    // From the middle of the limb.
    var off = vec3f(bind.x, 0., bind.z + .02 * size);
    if legs {
        off.x -= .125 * size * sign(bind.x);
        let under = min(hem, .90);
        free = smoothstep(under + .02, under - .12, y) * smoothstep(.19, .34, y);
    } else if arm {
        let limb = vec3f(.717 * sign(bind.x), -.697, 0.);
        off = bind - vec3f(.215 * size * sign(bind.x), .14 + 1.36 * size, -.015 * size);
        let down = dot(limb, off);
        let t = down / (.3 * size);
        free = smoothstep(.15, .6, t) * smoothstep(1.56, 1.2, t);
        off -= limb * down;
    } else if hem < .98 {
        let front = step(0., bind.z);
        let pack = skier.cloth.span.w;
        let bare = 1. - pack * mix(1., smoothstep(1.16, 1.28, y), front);
        // The sides draw the outline from behind and move least. A belt holds all of it.
        free = smoothstep(1.50, 1.36, y) * mix(1., smoothstep(.04, .12, abs(y - 1.085)), pack) * smoothstep(hem, hem + .05, y)
            * mix(1., smoothstep(.165, .11, abs(bind.x) / size), smoothstep(1.24, 1.34, y))
            * bare * mix(1., smoothstep(.03, .10, abs(bind.x)), front)
            * mix(1., .35, smoothstep(.09, .17, abs(bind.x) / size));
    }
    // Under a bib a fleece is tucked in and keeps still.
    if speed < .25 || free <= 0. {
        return out;
    }
    let kind = skier.cloth.ripple[u32(legs)];
    let way = wind * inverseSqrt(speed);
    let strength = speed / (speed + 120.) * free;
    // Straight away from the limb, so that a pocket goes with the cloth under it.
    let away = turned(real, normalize(off + vec3f(0., 0., 1e-4)));
    // Held against the body where it faces the wind, loose at the sides and behind.
    let lee = smoothstep(.65, -.25, -dot(away, way));
    // From the edge that meets the wind to the other, and down along the limb.
    let back = turned(vec4f(-real.xyz, real.w), way);
    let along = (dot(off, back) - .6 * bind.y) * kind.y;
    // The air comes in eddies: ripples run in trains, deep ones and shallow ones,
    // now closer and now wider, and each arm and leg has its own.
    let limb = f32(legs || arm) * sign(bind.x);
    let eddy = field(vec2f(along / 12.566371 - skier.cloth.passed[u32(legs)] * .5, 5. * (bind.x + bind.z) + 9.3 * limb));
    let phase = along - kind.z + 1.2 * limb + 3. * eddy.y;
    let depth = kind.x * strength * (.25 + 1.5 * eddy.x) * (.12 + .88 * lee);
    // Below the belt the air that fills the jacket has moved the skirt already.
    let fill = kind.w * mix(smoothstep(.96, 1.12, y), 1., f32(legs || arm));
    out.by += away * (depth * flap(phase) + fill * strength * (lee - .22) * (.7 + .6 * eddy.z));
    // Light runs over a ripple as smoothly as over the cloth: each corner leans with it. The
    // way it runs is the one in which `along` grows.
    let run = turned(real, back - vec3f(0., .6, 0.));
    out.n = normalize(out.n - (run - out.n * dot(run, out.n)) * depth * kind.y * climb(phase));
    return out;
}

// Distance to a line from `a` to `b`, as thick as each says.
fn limb(p: vec3f, a: vec4f, b: vec4f) -> f32 {
    let along = b.xyz - a.xyz;
    let t = saturate(dot(p - a.xyz, along) / dot(along, along));
    return length(p - a.xyz - along * t) - mix(a.w, b.w, t);
}

fn body(p: vec3f) -> f32 {
    var d = min(limb(p, skier.cloth.limbs[0], skier.cloth.limbs[1]), length(p - skier.cloth.limbs[2].xyz) - skier.cloth.limbs[2].w);
    for (var i = 4; i < 16; i += 3) {
        let middle = skier.cloth.limbs[i + 1];
        d = min(d, min(limb(p, skier.cloth.limbs[i], middle), limb(p, middle, skier.cloth.limbs[i + 2])));
    }
    return d;
}

// Light from around that a place on the clothes gets past the rest of the body. It goes by
// the pose of this moment: what an arm or a leg covers on one who stands is dark there, and
// light again as soon as they part. `p` is from the origin of the rig.
fn unshaded(p: vec3f, n: vec3f, slot: u32) -> f32 {
    // Everything else brings its own shade along.
    if !((slot >= 9u && slot <= 13u) || (slot >= 19u && slot <= 21u)) || skier.cloth.limbs[0].w == 0. {
        return 1.;
    }
    let real = skier.bones[0][0];
    let dual = skier.bones[0][1];
    let moved = 2. * (real.w * dual.xyz - dual.w * real.xyz + cross(real.xyz, dual.xyz));
    let back = vec4f(-real.xyz, real.w);
    let q = turned(back, p - moved);
    let m = turned(back, n);
    let size = max(skier.cloth.limbs[0].w / .155, .5);
    let base = clamp(body(q), -.03 * size, .02 * size);
    let near = saturate((body(q + m * .07 * size) - base) / (.07 * size));
    let far = saturate((body(q + m * .17 * size) - base) / (.17 * size));
    return max(1. - .35 * (1. - near) - .42 * (1. - far), .3);
}

// The height of a small fold where noise goes through its middle, 0 to 1. Its back is
// round: a sharp one makes two flat faces, which look like a crumpled triangle.
fn crease(t: f32) -> f32 {
    let off = 2. * t - 1.;
    return 1.07 - sqrt(off * off + .09);
}
