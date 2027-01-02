// Clothes in the wind. What hangs loose swings in `character/cloth.rs` and arrives
// here as an offset for places around the skirt of the jacket. What is sewn tight
// ripples right here, in the wind over each part of the body.

struct Cloth {
    // Wind over each part of the body, m/s, in the frame of the hips.
    wind: array<vec4f, 20>,
    // How far the skirt hangs from where the body holds it: 16 places around,
    // from the front to the left, in 3 rings down to the hem.
    skirt: array<vec4f, 48>,
    // Back, left and right sleeves, left and right trousers.
    folds: array<array<vec4f, 3>, 5>,
    // How far jacket and trousers fill, m, and how bent each knee is.
    fill: vec4f,
    // The loose ends of a scarf in 8 rows from the knot: how far the two edges are from
    // where the bones hold them, and how the face of the cloth has turned.
    ribbon: array<array<vec4f, 8>, 3>,
    passed: vec4f, // Hair in skier.wgsl reads y. z is 1 if the ribbon is a bandana's front.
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

// A rounded crest that dies away to either side. Height and slopes along
// and across the cloth, so the light follows the same shape as the outline.
fn crest(f: vec4f, at: vec2f) -> vec3f {
    let d = (at.x + at.y * f.y - f.x) * f.z;
    let h = max(0., 1. - d * d) * f.w;
    let slope = -4. * d * f.z * h;
    return vec3f(h * max(0., 1. - d * d), slope, slope * f.y);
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

// At `row` of the ribbon and `side` from one edge of it to the other.
fn ribboned(row: f32, side: f32, free: f32, n: vec3f, out: f32) -> Moved {
    let r = u32(row);
    let f = row - f32(r);
    let left = mix(skier.cloth.ribbon[0][r], skier.cloth.ribbon[0][r + 1u], f).xyz;
    let right = mix(skier.cloth.ribbon[1][r], skier.cloth.ribbon[1][r + 1u], f).xyz;
    let turn = mix(skier.cloth.ribbon[2][r], skier.cloth.ribbon[2][r + 1u], f).xyz;
    let hips = skier.bones[0][0];
    return Moved(turned(hips, mix(left, right, side)) * free, normalize(n + turned(hips, turn) * (out * free)));
}

// The corner of a bandana on the chest, held by what goes round the neck. `at` is a
// place on the 1.80 m skier. The ends are those in `ribbon.rs`.
fn fronted(at: vec3f, m: vec3f, n: vec3f) -> Moved {
    let down = (1.565 - at.y) / .13;
    return ribboned(clamp(down * 8. - 1., 0., 6.999), clamp(.5 + at.x / .12, 0., 1.), smoothstep(0., .3, down), n, m.z);
}

// `across` is the way from the middle of the ribbon, m.
fn flapped(m: vec3f, n: vec3f, across: f32, j: vec4u, wt: vec4f) -> Moved {
    // Links of the chain from the knot, as `tails` in `people/scarf.rs` shares them out.
    var held = 0.;
    var t = 0.;
    for (var i = 0; i < 4; i++) {
        let on = select(0., wt[i], j[i] >= 37u && j[i] <= 40u);
        held += on;
        t += on * (f32(j[i]) - 37.);
    }
    t = t / max(held, .01) + .15;
    let row = clamp(t / .6 - 1., 0., 6.999);
    // Sewn to the knot.
    let free = held * smoothstep(.1, .7, t);
    return ribboned(row, clamp(.5 + across / .09, 0., 1.), free, n, dot(m, vec3f(.249, -.797, .548)));
}

// `bind` is a place on the standing skier, `m` its way out there, `real` the turn
// that the bones give it, `n` the way out now. Only the place counts, never the cloth's own
// coordinates: those jump at seams, which would tear open.
fn blown(bind: vec3f, m: vec3f, real: vec4f, n: vec3f, slot: u32, across: f32, j: vec4u, wt: vec4f) -> Moved {
    var out = Moved(vec3f(0.), n);
    let size = skier.cloth.span.z;
    if size != 0. && slot == 21u && skier.cloth.passed.z != 0. {
        if bind.z > .02 {
            return fronted(vec3f(bind.x, bind.y - .14, bind.z) / size + vec3f(0., .14, 0.), m, n);
        }
        return out;
    }
    if size != 0. && slot == 21u && j.x >= 37u && j.x <= 40u {
        return flapped(m, n, across, j, wt);
    }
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
    var axis = vec3f(0., 1., 0.);
    var along = y;
    if legs {
        off.x -= .125 * size * sign(bind.x);
        let under = min(hem, .90);
        free = smoothstep(under + .02, under - .12, y) * smoothstep(.23, .36, y)
            * smoothstep(0., .055 * size, abs(bind.x));
    } else if arm {
        let limb = vec3f(.717 * sign(bind.x), -.697, 0.);
        off = bind - vec3f(.215 * size * sign(bind.x), .14 + 1.36 * size, -.015 * size);
        let down = dot(limb, off);
        let t = down / (.3 * size);
        free = smoothstep(.15, .6, t) * smoothstep(1.56, 1.2, t);
        off -= limb * down;
        axis = limb;
        along = down / size;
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
    let way = wind * inverseSqrt(speed);
    let strength = speed / (speed + 72.) * free;
    let radial = normalize(off + vec3f(0., 0., 1e-4));
    let away = turned(real, radial);
    let lee = smoothstep(-.5, .35, dot(away, way));
    let side = u32(bind.x < 0.);
    let part = select(select(0u, 1u + side, arm), 3u + side, legs);
    let slant = select(vec3f(1., 0., .38), vec3f(0., 0., 1.), arm);
    let at = vec2f(along, dot(off, slant) / size);
    let fold = crest(skier.cloth.folds[part][0], at) + crest(skier.cloth.folds[part][1], at)
        + crest(skier.cloth.folds[part][2], at);
    var loose = lee;
    var fill = skier.cloth.fill[u32(legs)];
    var press = .002;
    if legs {
        // The bend draws the front taut and leaves room in the crook.
        let knee = skier.cloth.fill[2u + side] * (1. - smoothstep(.04, .21, abs(y - .59)));
        loose *= 1. - knee * max(radial.z, -.35);
        fill *= 1. - knee * max(radial.z, 0.);
        // The shell of the boot comes right up under the cloth.
        press *= smoothstep(.34, .43, y);
    } else if !arm {
        fill *= smoothstep(.96, 1.12, y);
    }
    let height = fill * lee - min(press, .18 * fill) * (1. - lee) + loose * fold.x;
    out.by += away * (strength * height);
    let slope = turned(real, axis * fold.y + slant * fold.z);
    out.n = normalize(out.n - (slope - out.n * dot(slope, out.n)) * (strength * loose / size));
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
