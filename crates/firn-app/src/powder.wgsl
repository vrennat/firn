// One workgroup per parcel. Integer accumulation makes overlapping splats
// independent of workgroup order. A unit density is 4096 counts per voxel.
struct Grid {
    origin: vec4f,
    sun: vec4f
}

struct Dust {
    p: vec4f,
    info: vec4f,
    velocity: vec4f
}

@group(0) @binding(0) var<uniform> grid: Grid;
@group(0) @binding(1) var<storage, read_write> cells: array<atomic<u32>>;
@group(0) @binding(2) var<storage, read> particles: array<Dust>;
@group(0) @binding(3) var<storage,read_write> bounds:array<atomic<u32>,8>;
@group(0) @binding(4) var lit: texture_storage_3d<rgba8unorm, write>;

const size = vec3i(112, 64, 144);
fn index(p: vec3i) -> i32 {
    return p.x + size.x * (p.y + size.y * p.z);
}

fn inside(p: vec3i) -> bool {
    return all(p >= vec3i(0)) && all(p < size);
}

@compute @workgroup_size(64)
fn splat(@builtin(workgroup_id) id: vec3u, @builtin(local_invocation_index) thread: u32) {
    let copies = u32(grid.origin.w);
    let seed_i = id.x / 4u;
    let sub = id.x % 4u;
    if sub >= copies {
        return;
    }
    let d = particles[seed_i * copies + sub];
    if d.velocity.w == 0. || d.info.x < .001 {
        return;
    }
    let centre = (d.p.xyz - grid.origin.xyz) * 8.;
    let r = clamp(d.p.w * 10., 1.7, 10.);
    let width = i32(ceil(r)) * 2;
    let start = vec3i(floor(centre)) - width / 2;
    if any(start>=size) || any(start+width<=vec3i(0)) {return;}
    if thread==0u {
        // One conservative box per parcel, padded for trilinear taps.
        // Encode the lower end from the far face so zero clears both.
        let lo=vec3u(size-max(start-1,vec3i(0)));
        let hi=vec3u(min(start+width+1,size));
        for(var axis=0u;axis<3u;axis++){
            atomicMax(&bounds[axis],lo[axis]);
            atomicMax(&bounds[axis+4u],hi[axis]);
        }
    }
    for (var i = i32(thread); i < width * width * width; i += 64) {
        let p = start + vec3i(i%width, (i / width)%width, i / (width * width));
        if !inside(p) {
            continue;
        }
        let delta = (vec3f(p) + .5 - centre) / r;
        let kernel = saturate(1. - dot(delta, delta));
        if kernel > 0. {
            // Scale density across 4 continuous copies per seed for a smooth sheet.
            let density = d.info.x * kernel * kernel * 0.56 / r;
            atomicAdd(&cells[index(p)], u32(4096. * density));
        }
    }
}

// Integrate the sunward density once per cell, including the empty
// cells underneath the plume where the snow or the jacket catches shade.
@compute @workgroup_size(4, 4, 4)
fn illuminate(@builtin(global_invocation_id) id: vec3u) {
    let p = vec3i(id);
    if atomicLoad(&bounds[4]) == 0u {
        textureStore(lit, p, vec4f(0.));
        return;
    }
    let lo = size - vec3i(vec3u(
        atomicLoad(&bounds[0]),
        atomicLoad(&bounds[1]),
        atomicLoad(&bounds[2]),
    ));
    let hi = vec3i(vec3u(
        atomicLoad(&bounds[4]),
        atomicLoad(&bounds[5]),
        atomicLoad(&bounds[6]),
    ));
    // Extrude bounds toward -sun so empty voxels casting onto the plume or ground are kept.
    let reach = 34.0;
    let loExt = lo - vec3i(ceil(max(vec3f(0.), grid.sun.xyz * reach)));
    let hiExt = hi - vec3i(floor(min(vec3f(0.), grid.sun.xyz * reach)));
    if any(p < loExt) || any(p >= hiExt) {
        textureStore(lit, p, vec4f(0.));
        return;
    }
    var optical = 0.;
    for (var i = 0; i < 12; i++) {
        let stepD = f32(i) * (1.4 + f32(i) * 0.14) + 1.0;
        let q = p + vec3i(round(grid.sun.xyz * stepD));
        if inside(q) {
            optical += f32(atomicLoad(&cells[index(q)]));
        }
    }
    let fog = f32(atomicLoad(&cells[index(p)])) / 4096.;
    let margin = min(p, size - p - 1);
    let edge = saturate(f32(min(min(margin.x, margin.y), margin.z)) * .18);
    textureStore(lit, p, vec4f((1. - exp(-fog)) * edge, (1. - exp(-optical / 2450.)) * edge, 0., 0.));
}
