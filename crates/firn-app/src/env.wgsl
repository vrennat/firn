// Realtime prefiltered GGX alpine environment cubemap (sky + mountain skyline + snow bounce).
// Shared across snow, ice, goggles, skier, and PBR props via @group(1).

struct EnvParams {
    sun: vec4f,     // xyz: unit sun dir, w: storm (0..1)
    direct: vec4f,  // rgb: direct sun radiance, w: mip roughness (0..1)
    ambient: vec4f, // rgb: ambient sky radiance, w: face size (px)
    mood: vec4f,    // x: how bright the fixed colours of the day are (1, less at night)
    sky: array<vec4f, 32>,
}

@group(0) @binding(0) var<uniform> env: EnvParams;
@group(0) @binding(1) var outCube: texture_storage_2d_array<rgba16float, write>;
@group(0) @binding(2) var inCube: texture_cube<f32>;
@group(0) @binding(3) var linSampler: sampler;

fn faceDir(face: u32, uv: vec2f) -> vec3f {
    let a = uv * 2. - 1.;
    switch face {
        case 0u: { return normalize(vec3f( 1., -a.y, -a.x)); }
        case 1u: { return normalize(vec3f(-1., -a.y,  a.x)); }
        case 2u: { return normalize(vec3f( a.x,  1.,  a.y)); }
        case 3u: { return normalize(vec3f( a.x, -1., -a.y)); }
        case 4u: { return normalize(vec3f( a.x, -a.y,  1.)); }
        default: { return normalize(vec3f(-a.x, -a.y, -1.)); }
    }
}

fn envHash(p: vec2f) -> f32 {
    var q = fract(vec3f(p.xyx) * vec3f(.1031, .1030, .0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn envNoise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3. - 2. * f);
    return mix(
        mix(envHash(i), envHash(i + vec2f(1., 0.)), u.x),
        mix(envHash(i + vec2f(0., 1.)), envHash(i + vec2f(1., 1.)), u.x),
        u.y
    );
}

fn skyRadiance(v: vec3f) -> vec3f {
    let mu = saturate(dot(v, env.sun.xyz));
    let up = saturate(v.y);
    let storm = env.sun.w;
    let haze = exp(-up * 14.2);
    let day = env.mood.x;
    // The colours of the sky as `sky` in light.wgsl draws it.
    let zenith = vec3f(.029, .118, .282);
    let u = 31. * sqrt(up);
    let idx = min(30u, u32(u));
    let scatter = mix(env.sky[idx].xyz, env.sky[idx + 1u].xyz, u - f32(idx));
    let rayleigh = scatter * (.75 + .75 * mu * mu) * vec3f(.36, .81, 2.6);
    var clear = mix(mix(zenith, vec3f(.58, .85, 1.10), haze), rayleigh, .19);
    clear = (clear + vec3f(.43, .66, .83) * .35 * pow(mu, 7.)) * day
        + env.direct.rgb * (.28 * pow(mu, 24.) + .55 * pow(mu, 96.) + 4.5 * smoothstep(.9985, .9997, mu));

    let ovHorizon = vec3f(.44, .55, .76) + vec3f(.20, .21, .23) * (.35 * pow(mu, 4.) + .25 * pow(mu, 16.)) * (1. - .42 * storm);
    let ovZenith = vec3f(.235, .325, .515);
    let overcast = mix(ovHorizon, ovZenith, pow(up, .58));
    let sky = mix(clear, overcast * day, storm);

    // Distant alpine ridge band + snow-covered slope ground bounce.
    let lon = atan2(v.x, v.z);
    let ridge = .035 + .11 * envNoise(vec2f(lon * 2.4 + 4., 1.5)) + .045 * envNoise(vec2f(lon * 7.2, 5.1));
    let azSun = saturate(dot(normalize(v.xz + vec2f(1e-4)), normalize(env.sun.xz + vec2f(1e-4))) * .55 + .45);
    let crag = envNoise(vec2f(lon * 14., v.y * 28.));
    let snowPeak = (env.ambient.rgb * .95 + env.direct.rgb * (.22 + .72 * azSun)) * vec3f(.89, .96, 1.);
    let rockFace = vec3f(.07, .10, .18) * day + env.ambient.rgb * .30;
    let mountains = mix(rockFace, snowPeak, smoothstep(.26, .66, crag + v.y * .9));
    let above = mix(mountains, sky, smoothstep(ridge - .015, ridge + .025, v.y));

    let ground = (env.ambient.rgb * .85 + env.direct.rgb * (.42 * saturate(env.sun.y + .22))) * vec3f(.86, .94, 1.);
    return mix(ground, above, smoothstep(-.04, .03, v.y));
}

@compute @workgroup_size(8, 8, 1)
fn bake_env(@builtin(global_invocation_id) id: vec3u) {
    let size = u32(env.ambient.w);
    if id.x >= size || id.y >= size || id.z >= 6u {
        return;
    }
    let uv = (vec2f(id.xy) + .5) / f32(size);
    let d = faceDir(id.z, uv);
    textureStore(outCube, vec2i(id.xy), i32(id.z), vec4f(skyRadiance(d), 1.));
}

fn hammersley(i: u32, n: u32) -> vec2f {
    var b = i;
    b = (b << 16u) | (b >> 16u);
    b = ((b & 0x55555555u) << 1u) | ((b & 0xAAAAAAAAu) >> 1u);
    b = ((b & 0x33333333u) << 2u) | ((b & 0xCCCCCCCCu) >> 2u);
    b = ((b & 0x0F0F0F0Fu) << 4u) | ((b & 0xF0F0F0F0u) >> 4u);
    b = ((b & 0x00FF00FFu) << 8u) | ((b & 0xFF00FF00u) >> 8u);
    return vec2f(f32(i) / f32(n), f32(b) * 2.3283064365386963e-10);
}

@compute @workgroup_size(8, 8, 1)
fn prefilter_env(@builtin(global_invocation_id) id: vec3u) {
    let size = u32(env.ambient.w);
    if id.x >= size || id.y >= size || id.z >= 6u {
        return;
    }
    let uv = (vec2f(id.xy) + .5) / f32(size);
    let n = faceDir(id.z, uv);
    let up = select(vec3f(1., 0., 0.), vec3f(0., 1., 0.), abs(n.y) < .99);
    let t = normalize(cross(up, n));
    let b = cross(n, t);
    let rough = max(env.direct.w, .05);
    let a = rough * rough;
    let a2 = a * a;
    var sum = vec3f(0.);
    var weight = 0.;
    const SAMPLES = 32u;
    for (var i = 0u; i < SAMPLES; i++) {
        let xi = hammersley(i, SAMPLES);
        let phi = 6.2831853 * xi.x;
        let cosT = sqrt((1. - xi.y) / (1. + (a2 - 1.) * xi.y));
        let sinT = sqrt(max(0., 1. - cosT * cosT));
        let h = t * (cos(phi) * sinT) + b * (sin(phi) * sinT) + n * cosT;
        let l = normalize(2. * dot(n, h) * h - n);
        let ndl = saturate(dot(n, l));
        if ndl > 0. {
            sum += textureSampleLevel(inCube, linSampler, l, 0.).rgb * ndl;
            weight += ndl;
        }
    }
    let col = sum / max(weight, 1e-4);
    textureStore(outCube, vec2i(id.xy), i32(id.z), vec4f(col, 1.));
}
