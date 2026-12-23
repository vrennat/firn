struct Frame {
    vp: mat4x4f,
    inverse: mat4x4f,
    eye: vec4f,
    sun: vec4f,
    levels: array<vec4f, 10>,
    lights: array<mat4x4f, 2>,
    baked: vec4f,
    direct: vec4f,
    ambient: vec4f,
    effects: vec4f,
    grooves: vec4f,
    groom: vec4f,
    previous: mat4x4f,
    sky: array<vec4f, 32>
}

@group(0) @binding(0) var<uniform> frame: Frame;

fn hash(p: vec2f) -> f32 {
    var q = fract(vec3f(p.xyx) * vec3f(.1031, .1030, .0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3. - 2. * f);
    return mix(mix(hash(i), hash(i + vec2f(1, 0)), u.x), mix(hash(i + vec2f(0, 1)), hash(i + 1.), u.x), u.y);
}

@group(1) @binding(0) var shadows: texture_depth_2d_array;
@group(1) @binding(1) var comparison: sampler_comparison;
@group(1) @binding(2) var horizon: texture_2d<f32>;

fn terrainLight(p: vec3f) -> f32 {
    let uv = (p.xz + frame.eye.xz - frame.baked.xy) * frame.baked.zw;
    return 1. - textureLoad(horizon, vec2i(uv * vec2f(textureDimensions(horizon))), 0).r;
}

fn sunlight(p: vec3f, n: vec3f) -> f32 {
    var illumination = terrainLight(p);
    for (var i = 1; i >= 0; i--) {
        let near = i == 0;
        let q = frame.lights[i] * vec4f(p + n * select(.098, .015, near), 1);
        let edge = max(abs(q.x), abs(q.y));
        let tap = textureSampleCompareLevel(shadows, comparison, q.xy * vec2f(.5, -.5) + .5, i, q.z + select(.00038, .000045, near));
        illumination = mix(illumination, tap * terrainLight(p), 1. - smoothstep(.81, .99, edge));
    }
    return illumination;
}

fn air(p: vec3f, col: vec3f) -> vec3f {
    let d = length(p);
    let forward = saturate(dot(p / d, frame.sun.xyz));
    let mist = vec3f(.39, .635, 1.) + vec3f(.94, .58, .26) * pow(forward, 9.);
    let optical = d * frame.ambient.w * exp(clamp(-p.y * .002, -1., .6));
    return mix(col, mist, 1. - exp(-optical));
}

struct Screen {
    @builtin(position) pos: vec4f,
    @location(0) ray: vec3f
}

@vertex fn dome(@builtin(vertex_index) i: u32) -> Screen {
    let xy = vec2f(f32(i&1u) * 4. - 1., f32(i>>1u) * 4. - 1.);
    let p = vec4f(xy, 0., 1.);
    return Screen(p, (frame.inverse * p).xyz);
}

// Angular ridgelines, with ravines running down from each summit.
fn ridge(a: f32) -> f32 {
    let p = vec2f(a, 1.2);
    return .11 - abs(fract(a) - .5) * .32 + .05 * noise(p * 4.) + .022 * noise(p * 13.) + .011 * noise(p * 38.) + .005 * noise(p * 101.);
}

fn peaks(ray: vec3f, background: vec3f) -> vec3f {
    // Intersect nested mountain belts fixed in world space. The nearer
    // foothills move faster than the high summits as the camera traverses.
    let eye = frame.eye.xyz - vec3f(140., 172., 280.);
    let horizontal = ray.xz / max(.0001, length(ray.xz));
    let along = dot(eye.xz, horizontal);
    var c = background;
    for (var k = 0; k < 3; k++) {
        let depth = f32(k);
        let radius = array<f32, 3>(10500., 5200., 2950.)[k];
        let t = sqrt(max(1., along * along + radius * radius - dot(eye.xz, eye.xz))) - along;
        let hit = eye.xz + horizontal * t;
        let y = (eye.y + ray.y * t / max(.001, length(ray.xz))) / radius;
        let a = atan2(hit.x, hit.y) / 6.2831853;
        let initial = a * (7. + 4. * depth) + 13.4 * depth;
        let block = hit / radius * (1.9 + depth);
        let u = initial + .26 * noise(block) + .09 * noise(block * 3.1);
        let h = ridge(u) - depth * .059 - .064;
        if y<h {
            let delta = h - y;
            let side = fract(u) - .5;
            let baseY = y + depth * .059 + .064;
            // Fan spurs out from the summit, using successively finer folds.
            let spurs = side / (.52 + 2.6 * (.22 - baseY)) + .27 * baseY;
            let q = vec2f(spurs + u - side, baseY);
            let fine = noise(q * 102.) + .46 * noise(q * 251.);
            let fold = abs(fract(spurs * 6. + .25 * noise(q * 22.) + .06 * fine) - .5);
            let slope = side + .82 * (fold - .25) + .14 * noise(q * 30.) - .08;
            let face = smoothstep(-.045, .025, slope + .12 * dot(horizontal, frame.sun.xz));
            let frost = 1. - smoothstep(.125, .146, delta + fold * .12 - .049 * fine + .04 * noise(q * 18.));
            let rock = mix(vec3f(.017, .035, .15), vec3f(.265, .299, .48), face);
            let snow = mix(vec3f(.115, .27, .63), vec3f(1.5, 1.22, 1.), face);
            c = mix(mix(rock, snow, frost), vec3f(.25, .53, .95), clamp(.60 - .20 * depth + delta * 2.8, .0, .96));
        }
    }
    // Tree-covered foothills at the base of the cirque.
    let uv = horizontal * 7. + eye.xz * .0033;
    let h = -.19 + .144 * noise(uv) + .041 * noise(uv * 3.) + .015 * noise(uv * 7.) + .004 * noise(uv * 81.);
    let rel = ray.y + eye.y * .00048;
    let roll = noise(uv * 4. + rel * 17.);
    let fold = noise(uv * 21. + rel * 44.);
    let canopy = noise(uv * 190. + rel * 181.);
    let belt = vec3f(.045, .16, .33) + vec3f(.2, .23, .38) * (roll * .44 + .26 * fold + .18 * canopy);
    let clearings = smoothstep(.44, .66, roll + .23 * fold + .08 * canopy);
    let skirt = mix(belt, vec3f(.26, .46, .8), clearings * .78);
    let far = mix(c, skirt, 1. - smoothstep(h - .002, h, rel));
    // A closer forested ridge, kept separate from the sharp glacier faces.
    let foot = horizontal * 4.2 + eye.xz * .004;
    let crest = -.258 + .133 * noise(foot) + .042 * noise(foot * 4.) + .004 * noise(foot * 93.);
    let trees = noise(foot * 300. + rel * 190.) * .25 + noise(foot * 23. + rel * 41.) * .34 + noise(foot * 3. + rel * 13.) * .41;
    let forest = mix(vec3f(.027, .105, .24), vec3f(.27, .46, .74), smoothstep(.12, .88, trees));
    return mix(far, forest, (1. - smoothstep(crest - .002, crest, rel)) * smoothstep(-.47, -.26, rel));
}

@fragment fn sky(s: Screen) -> @location(0) vec4f {
    let v = normalize(s.ray);
    let mu = saturate(dot(v, frame.sun.xyz));
    let haze = exp(-max(v.y, 0.) * 14.2);
    let zenith = vec3f(.004, .024, .375);
    let u = 31. * sqrt(saturate(v.y));
    let idx = min(30u, u32(u));
    let scatter = mix(frame.sky[idx].xyz, frame.sky[idx + 1u].xyz, u - f32(idx));
    let rayleigh = scatter * (.75 + .75 * mu * mu) * vec3f(.36, .81, 2.6);
    var c = mix(mix(zenith, vec3f(.42, .87, 1.35), haze), rayleigh, .24);
    let cloud = v.xz / max(.02, v.y) * vec2f(1.5, 3.) + frame.eye.xz * .0003;
    let field = noise(cloud) + .43 * noise(cloud * 2.9) + .17 * noise(cloud * 7.8);
    c = mix(c, vec3f(1.2, 1.27, 1.5), .87 * smoothstep(.91, 1.27, field) * smoothstep(.03, .24, v.y));
    c += vec3f(1., .79, .49) * (.44 * pow(mu, 9.) + .74 * pow(mu, 96.) + 13. * smoothstep(.99956, .99973, mu));
    return vec4f(mix(peaks(v, c), vec3f(.39, .5, .73), frame.sun.w), 1);
}
