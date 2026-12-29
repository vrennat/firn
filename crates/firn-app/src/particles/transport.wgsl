// Coupled to spawn.wgsl. The first two entries of kicks are the occupied
// bounds measured inward from opposite corners (all zero for an empty grid).
// Remaining entries store momentum and extinction per metre. Fixed-point
// additions make the result independent of workgroup order.
struct Kick {
    x: atomic<i32>,
    y: atomic<i32>,
    z: atomic<i32>,
    dust: atomic<i32>,
}

@group(0) @binding(8) var<storage, read_write> kicks: array<Kick>;
@group(1) @binding(0) var sourceAir: texture_3d<f32>;
@group(1) @binding(1) var airFilter: sampler;
@group(1) @binding(2) var nextAir: texture_storage_3d<rgba16float, write>;

fn entrain(q: vec3f, velocity: vec3f, dust: f32, pull: f32) {
    let base = vec3i(floor(q));
    if any(base < vec3i(0)) || any(base >= SIDE - vec3i(1)) {return;}
    if dust > 0. {
        atomicMax(&kicks[0].x, SIDE.x - base.x);
        atomicMax(&kicks[0].y, SIDE.y - base.y);
        atomicMax(&kicks[0].z, SIDE.z - base.z);
        atomicMax(&kicks[1].x, base.x + 2);
        atomicMax(&kicks[1].y, base.y + 2);
        atomicMax(&kicks[1].z, base.z + 2);
    }
    // Velocity in the slope-following axes. Cap one piece's contribution
    // even for a crash where thousands of pieces can share a cell.
    let v = vec3f(velocity.x, velocity.y - dot(grid.lean.xy, velocity.xz), velocity.z);
    let amount = clamp(vec4f(v * pull, dust), vec4f(-24.), vec4f(24.));
    let f = fract(q);
    for (var i = 0; i < 8; i++) {
        let offset = vec3i(i & 1, (i >> 1) & 1, i >> 2);
        let w = mix(1. - f, f, vec3f(offset));
        let a = vec4i(round(amount * (w.x * w.y * w.z * FIXED)));
        let index = 2u + cell(base + offset);
        atomicAdd(&kicks[index].x, a.x);
        atomicAdd(&kicks[index].y, a.y);
        atomicAdd(&kicks[index].z, a.z);
        atomicAdd(&kicks[index].dust, a.w);
    }
}

fn pushed(at: vec3i) -> vec4f {
    let i = 2u + cell(at);
    return vec4f(f32(atomicLoad(&kicks[i].x)), f32(atomicLoad(&kicks[i].y)),
        f32(atomicLoad(&kicks[i].z)), f32(atomicLoad(&kicks[i].dust))) / FIXED;
}

const DX = vec3i(1, 0, 0);
const DY = vec3i(0, 1, 0);
const DZ = vec3i(0, 0, 1);

// Air shares a clump's momentum with the adjacent cells. Divide by the
// mass of the local mix so a hard slash doesn't send the wake flying.
@compute @workgroup_size(4, 4, 4) fn gatherPowder(@builtin(global_invocation_id) id: vec3u) {
    let at = vec3i(id);
    if any(at == vec3i(0)) || any(at >= SIDE - vec3i(1)) {
        textureStore(nextAir, at, vec4f(0.));
        return;
    }
    let near = pushed(at - DX) + pushed(at + DX) + pushed(at - DY)
        + pushed(at + DY) + pushed(at - DZ) + pushed(at + DZ);
    let mixAt = .34 * pushed(at) + .11 * near;
    let v = mixAt.xyz / (.46 + .22 * mixAt.w + .16 * length(mixAt.xyz));
    textureStore(nextAir, at, vec4f(v, mixAt.w));
}

fn divergence(at: vec3i) -> f32 {
    let v = textureLoad(sourceAir, at, 0).xyz;
    return v.x + v.y + v.z - textureLoad(sourceAir, at - DX, 0).x
        - textureLoad(sourceAir, at - DY, 0).y - textureLoad(sourceAir, at - DZ, 0).z;
}

fn sampleAir(q: vec3f) -> vec4f {
    return textureSampleLevel(sourceAir, airFilter, q / vec3f(SIDE), 0.);
}

// One Jacobi pressure step from rest, with paired backward/forward
// differences. It turns the flow around the sides of the moving plug.
// Backtrace the fine snow through it over the last fraction of its flight.
// The longer path (including gravity and launch wind) is already in spawn.
@compute @workgroup_size(4, 4, 4) fn carryPowder(@builtin(global_invocation_id) id: vec3u) {
    let at = vec3i(id);
    let src = textureLoad(sourceAir, at, 0);
    if all(src == vec4f(0.)) {
        textureStore(nextAir, at, vec4f(0.));
        return;
    }
    let correction = (vec3f(divergence(at + DX), divergence(at + DY),
        divergence(at + DZ)) - divergence(at)) / 6.;
    let flow = src.xyz + correction - vec3f(0., .38, 0.);
    let q = vec3f(at) + .5;
    let offset = flow * (.084 / grid.corner.w);
    let pulled = sampleAir(q - offset).w;
    let dust = mix(src.w, pulled, .78);
    // Preserve gaps between the rolls. Use the same backtrace as
    // the dust, then carry small billows through the integrated wind.
    // The field must replay without depending on the previous picture.
    var local = (q - offset) * grid.corner.w;
    local.y += dot(grid.lean.xy, local.xz);
    let w = local + (cfg.eye.xyz + grid.corner.xyz);
    let phase = w.xz - .25 * cfg.windDir.zw;
    let twist = noise(phase * 1.7 + w.y * vec2f(.54,-1.36));
    let billow = noise(phase.yx * 2.8 + w.y * vec2f(-1.9,1.12) + twist);
    let roll = smoothstep(.30,.70,.63*billow+.37*twist);
    textureStore(nextAir, at, vec4f(flow,dust*mix(.21,1.79,roll)));
}

// Store density and its incident light premultiplied so filtering across
// a thin edge cannot turn a sunlit wisp grey.
@compute @workgroup_size(4, 4, 4) fn lightPowder(@builtin(global_invocation_id) id: vec3u) {
    let at = vec3i(id);
    let dust = textureLoad(sourceAir, at, 0).w;
    if dust < .002 {
        textureStore(nextAir, at, vec4f(0.));
        return;
    }
    let q = vec3f(at) + .5;
    let side = grid.corner.w;
    var sun = cfg.sun.xyz;
    sun.y -= dot(sun.xz, grid.lean.xy);
    var shadow = .5 * dust;
    var sky = .5 * dust;
    for (var i = 1; i <= 7; i++) {
        shadow += sampleAir(q + sun * f32(i)).w;
        if i <= 3 {
            sky += sampleAir(q + vec3f(0., f32(i), 0.)).w;
        }
    }
    let direct = .16 + .84 * exp(-1.08 * shadow * side);
    let ambient = .53 + .47 * exp(-.78 * sky * side);
    var p = q * side;
    p.y += dot(p.xz, grid.lean.xy);
    p += grid.corner.xyz;
    let visible = smoothstep(.75, 2.25, length(p)) * mix(.018, 1., open(p));
    textureStore(nextAir, at, vec4f(1., direct, ambient, 0.) * (visible * min(dust, 6.)));
}
